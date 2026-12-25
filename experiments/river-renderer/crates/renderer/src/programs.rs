//! Was aus den Shadern entsteht (Module, Layouts, Pipelines), gehört dem GPU-Gerät, nicht dem
//! Renderer. Im Spiel baut jeder neue Weltstand einen Renderer, an den Shadern ändert sich
//! dabei nichts. Gemessen (M4 Max, 1728×1052, 20 Übernahmen, 2026-12-24): Bau des Nachfolgers 706
//! statt 1349 ms, weiter etwa zwei Bilder über 25 ms je Übernahme.
//!
//! Schlüssel ist der ganze Inhalt: beim Modul Name und zusammengesetzter Text, sonst die
//! vollständige Beschreibung. Ein geänderter Shader oder Schalter trifft also nie auf etwas Altes.
//!
//! Geteilt wird, was zwischen [`Programs::enter`] und [`Entered::keep`] entsteht, über
//! [`Reused`] und [`module`]. Außerhalb entsteht alles neu. In den Vorrat kommt es erst mit
//! `keep`: Eine ungültige Pipeline meldet wgpu nicht am Aufruf, sondern erst am Ende des Baus.

use std::cell::RefCell;
use std::convert::Infallible;
use std::marker::PhantomData;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// So viele Bauten lang bleibt liegen, wonach keiner fragt (alte Fassungen beim Bearbeiten der
/// Shader).
const KEEP: u64 = 8;
/// Bind-Group-Layouts verfallen nie. Einige behält der Renderer beim Neuladen (Taste R), ohne nach
/// ihnen zu fragen, und an ihnen hängen die Schlüssel der Pipelines. Es werden nicht mehr: Sie stehen
/// im Rust-Code, nicht im Shader.
const FOREVER: u64 = u64::MAX;

/// Der Vorrat eines Geräts, s. [`crate::Gpu::programs`].
#[derive(Clone, Default)]
pub struct Programs(Arc<Mutex<Stock>>);

#[derive(Default)]
struct Stock {
    /// Zählt die gelungenen Bauten.
    build: u64,
    /// S. [`Programs::made`].
    made: usize,
    modules: Vec<Slot<wgpu::ShaderModule>>,
    groups: Vec<Slot<wgpu::BindGroupLayout>>,
    layouts: Vec<Slot<wgpu::PipelineLayout>>,
    render: Vec<Slot<wgpu::RenderPipeline>>,
    compute: Vec<Slot<wgpu::ComputePipeline>>,
    #[cfg(test)]
    plain: Vec<Slot<u32>>,
}

struct Slot<T> {
    key: Key,
    object: T,
    used: u64,
}

/// `text` ist alles, was sich ausschreiben lässt. GPU-Objekte stehen selbst in `parts`: Solange der
/// Platz lebt, kann kein anderes ihre Kennung bekommen. Dazu gehört das Gerät, Pipelines haben es über
/// ihr Modul.
#[derive(PartialEq)]
struct Key {
    text: String,
    parts: Vec<Option<Part>>,
}

#[derive(PartialEq)]
enum Part {
    Device(wgpu::Device),
    Module(wgpu::ShaderModule),
    Groups(wgpu::BindGroupLayout),
    Layout(wgpu::PipelineLayout),
}

thread_local! {
    /// Vorrat des laufenden Baus und was in ihm neu entstand.
    static ACTIVE: RefCell<Option<(Programs, Stock)>> = const { RefCell::new(None) };
}

/// Bis zu ihrem Ende teilt dieser Thread, s. [`Programs::enter`]. Der Zeiger hält sie auf ihm fest
/// (`!Send`): Anderswo beendet, träfe sie den falschen Bau.
pub(crate) struct Entered(PhantomData<*const ()>);

impl Programs {
    /// Ein Bau beginnt. Ohne [`Entered::keep`] bleibt nichts von ihm. Je Thread läuft höchstens
    /// einer: Ein innerer nähme dem äußeren still, was er gesammelt hat.
    pub(crate) fn enter(&self) -> Entered {
        assert!(ACTIVE.with_borrow(Option::is_none), "ein Bau im Bau");
        ACTIVE.set(Some((self.clone(), Stock::default())));
        Entered(PhantomData)
    }

    /// So viele Module, Layouts und Pipelines haben gelungene Bauten hinterlassen.
    pub fn made(&self) -> usize {
        self.lock().made
    }

    fn lock(&self) -> MutexGuard<'_, Stock> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Entered {
    /// Der Bau gelang: Was in ihm entstand, gehört jetzt allen.
    pub(crate) fn keep(self) {
        if let Some((programs, new)) = ACTIVE.take() {
            programs.lock().add(new);
        }
    }
}

impl Drop for Entered {
    fn drop(&mut self) {
        ACTIVE.set(None);
    }
}

impl Stock {
    fn add(&mut self, new: Stock) {
        self.build += 1;
        let (build, made) = (self.build, &mut self.made);
        fn merge<T>(slots: &mut Vec<Slot<T>>, new: Vec<Slot<T>>, keep: u64, build: u64, made: &mut usize) {
            for slot in new {
                // Ein gleichzeitiger Bau kann schneller gewesen sein. Was an unserem Modul oder
                // Bind-Group-Layout hängt, das dann wegfällt, trifft keiner mehr; es verfällt mit KEEP.
                if slots.iter().all(|s| s.key != slot.key) {
                    slots.push(Slot { used: build, ..slot });
                    *made += 1;
                }
            }
            slots.retain(|s| build - s.used <= keep);
        }
        merge(&mut self.modules, new.modules, KEEP, build, made);
        merge(&mut self.groups, new.groups, FOREVER, build, made);
        merge(&mut self.layouts, new.layouts, KEEP, build, made);
        merge(&mut self.render, new.render, KEEP, build, made);
        merge(&mut self.compute, new.compute, KEEP, build, made);
        #[cfg(test)]
        merge(&mut self.plain, new.plain, KEEP, build, made);
    }
}

fn take<T: Clone, E>(
    slots: fn(&mut Stock) -> &mut Vec<Slot<T>>,
    key: impl FnOnce() -> Key,
    make: impl FnOnce() -> Result<T, E>,
) -> Result<T, E> {
    let found = ACTIVE.with_borrow_mut(|active| {
        let (programs, new) = active.as_mut()?;
        let key = key();
        if let Some(s) = slots(new).iter().find(|s| s.key == key) {
            return Some(Ok(s.object.clone()));
        }
        let mut stock = programs.lock();
        let build = stock.build + 1;
        let Some(s) = slots(&mut stock).iter_mut().find(|s| s.key == key) else { return Some(Err(key)) };
        s.used = build;
        Some(Ok(s.object.clone()))
    });
    let key = match found {
        None => return make(),
        Some(Ok(object)) => return Ok(object),
        Some(Err(key)) => key,
    };
    let object = make()?;
    ACTIVE.with_borrow_mut(|active| {
        if let Some((_, new)) = active {
            slots(new).push(Slot { key, object: object.clone(), used: 0 });
        }
    });
    Ok(object)
}

fn sure<T>(result: Result<T, Infallible>) -> T {
    match result {
        Ok(object) => object,
    }
}

/// Modul zum fertigen Text `code` der Datei `entry`; `make` prüft und übersetzt ihn.
pub(crate) fn module<E>(
    device: &wgpu::Device,
    entry: &str,
    code: &str,
    make: impl FnOnce() -> Result<wgpu::ShaderModule, E>,
) -> Result<wgpu::ShaderModule, E> {
    let key = || Key { parts: vec![Some(Part::Device(device.clone()))], ..module_key(entry, code) };
    take(|s| &mut s.modules, key, make)
}

/// Der Name gehört dazu, weil wgpu das Modul in Fehlermeldungen so nennt. Das Nullzeichen trennt
/// eindeutig, in Dateinamen kommt es nicht vor.
fn module_key(entry: &str, code: &str) -> Key {
    Key { text: format!("{entry}\0{code}"), parts: Vec::new() }
}

/// Wie die Aufrufe `create_…` des Geräts, aber aus dem Vorrat. Ein Test hält fest, dass im
/// Renderer niemand daran vorbeigeht.
pub(crate) trait Reused {
    fn group_layout(&self, desc: &wgpu::BindGroupLayoutDescriptor) -> wgpu::BindGroupLayout;
    fn pipeline_layout(&self, desc: &wgpu::PipelineLayoutDescriptor) -> wgpu::PipelineLayout;
    fn render_pipeline(&self, desc: &wgpu::RenderPipelineDescriptor) -> wgpu::RenderPipeline;
    fn compute_pipeline(&self, desc: &wgpu::ComputePipelineDescriptor) -> wgpu::ComputePipeline;
}

// Die Beschreibungen sind vollständig zerlegt: Kommt mit wgpu ein Feld hinzu, bricht der Bau,
// statt dass es im Schlüssel fehlt.
impl Reused for wgpu::Device {
    fn group_layout(&self, desc: &wgpu::BindGroupLayoutDescriptor) -> wgpu::BindGroupLayout {
        let wgpu::BindGroupLayoutDescriptor { label, entries } = desc;
        let key = || Key { text: format!("{:?}", (label, entries)), parts: vec![Some(Part::Device(self.clone()))] };
        sure(take(|s| &mut s.groups, key, || Ok(self.create_bind_group_layout(desc))))
    }

    fn pipeline_layout(&self, desc: &wgpu::PipelineLayoutDescriptor) -> wgpu::PipelineLayout {
        let wgpu::PipelineLayoutDescriptor { label, bind_group_layouts, immediate_size } = desc;
        let groups = bind_group_layouts.iter().map(|g| g.map(|g| Part::Groups(g.clone())));
        let key = || Key {
            text: format!("{:?}", (label, immediate_size)),
            parts: std::iter::once(Some(Part::Device(self.clone()))).chain(groups).collect(),
        };
        sure(take(|s| &mut s.layouts, key, || Ok(self.create_pipeline_layout(desc))))
    }

    fn render_pipeline(&self, desc: &wgpu::RenderPipelineDescriptor) -> wgpu::RenderPipeline {
        let wgpu::RenderPipelineDescriptor {
            label,
            layout,
            vertex,
            primitive,
            depth_stencil,
            multisample,
            fragment,
            multiview_mask,
            cache: _,
        } = desc;
        let key = || {
            let wgpu::VertexState { module, entry_point, compilation_options, buffers } = vertex;
            let first = (entry_point, compilation_options, buffers);
            let second = fragment.as_ref().map(|f| {
                let wgpu::FragmentState { module: _, entry_point, compilation_options, targets } = f;
                (entry_point, compilation_options, targets)
            });
            let rest = (primitive, depth_stencil, multisample, multiview_mask);
            Key {
                text: format!("{:?}", (label, first, second, rest)),
                parts: vec![
                    layout.map(|l| Part::Layout(l.clone())),
                    Some(Part::Module((*module).clone())),
                    fragment.as_ref().map(|f| Part::Module(f.module.clone())),
                ],
            }
        };
        sure(take(|s| &mut s.render, key, || Ok(self.create_render_pipeline(desc))))
    }

    fn compute_pipeline(&self, desc: &wgpu::ComputePipelineDescriptor) -> wgpu::ComputePipeline {
        let wgpu::ComputePipelineDescriptor { label, layout, module, entry_point, compilation_options, cache: _ } =
            desc;
        let key = || Key {
            text: format!("{:?}", (label, entry_point, compilation_options)),
            parts: vec![layout.map(|l| Part::Layout(l.clone())), Some(Part::Module((*module).clone()))],
        };
        sure(take(|s| &mut s.compute, key, || Ok(self.create_compute_pipeline(desc))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Baut mit allen `texts`; was dabei neu entsteht, ist `next`.
    fn build(programs: &Programs, next: u32, texts: &[&str]) -> Vec<u32> {
        let entered = programs.enter();
        let got = texts.iter().map(|t| get(t, next)).collect();
        entered.keep();
        got
    }

    fn get(text: &str, next: u32) -> u32 {
        sure(take(|s| &mut s.plain, || Key { text: text.into(), parts: Vec::new() }, || Ok(next)))
    }

    #[test]
    fn the_same_text_is_made_once_per_device() {
        let (one, other) = (Programs::default(), Programs::default());
        assert_eq!(build(&one, 1, &["a", "b", "a"]), [1, 1, 1]);
        assert_eq!(build(&one, 2, &["b", "c"]), [1, 2]);
        assert_eq!(one.made(), 3);
        assert_eq!(build(&other, 3, &["b"]), [3], "ein anderes Gerät hat einen eigenen Vorrat");
    }

    #[test]
    fn nothing_is_shared_outside_a_build() {
        let programs = Programs::default();
        build(&programs, 1, &["a"]);
        assert_eq!(get("a", 2), 2);
        assert!(ACTIVE.with_borrow(Option::is_none));
    }

    #[test]
    #[should_panic(expected = "ein Bau im Bau")]
    fn a_build_within_a_build_is_refused() {
        let programs = Programs::default();
        let _outer = programs.enter();
        programs.enter();
    }

    #[test]
    fn a_module_is_known_by_name_and_text() {
        assert!(module_key("a.wgsl", "x") == module_key("a.wgsl", "x"));
        assert!(module_key("a.wgsl", "x") != module_key("b.wgsl", "x"));
        assert!(module_key("a", "bx") != module_key("ab", "x"));
    }

    /// Ob eine Pipeline gültig ist, weiß erst das Ende des Baus. Bis dahin sieht sie niemand sonst,
    /// auch kein Bau auf einem anderen Thread.
    #[test]
    fn a_failed_build_leaves_nothing() {
        let programs = Programs::default();
        let failing = programs.enter();
        assert_eq!((get("a", 1), get("a", 2)), (1, 1));
        let beside = std::thread::scope(|s| s.spawn(|| build(&programs, 3, &["a"])).join().unwrap());
        assert_eq!(beside, [3]);
        drop(failing);
        assert_eq!(build(&programs, 4, &["a"]), [3]);
        assert_eq!(programs.made(), 1);
    }

    /// Baut ein zweiter gleichzeitig dasselbe Modul oder Layout, bleibt eins davon.
    #[test]
    fn two_builds_at_once_leave_one() {
        let programs = Programs::default();
        let first = programs.enter();
        get("a", 1);
        std::thread::scope(|s| s.spawn(|| build(&programs, 2, &["a"])).join().unwrap());
        first.keep();
        assert_eq!((build(&programs, 3, &["a"]), programs.lock().plain.len()), (vec![2], 1));
    }

    #[test]
    fn only_what_stays_unused_goes() {
        let programs = Programs::default();
        build(&programs, 1, &["alt", "bleibt"]);
        build(&programs, 2, &["alt", "bleibt"]);
        for _ in 0..KEEP {
            assert_eq!(build(&programs, 2, &["bleibt"]), [1]);
        }
        assert_eq!(programs.lock().plain.len(), 2, "so lange liegt es noch");
        build(&programs, 2, &["bleibt"]);
        assert_eq!(programs.lock().plain.len(), 1);
    }
}
