# wgpu auf Metal (Apple M4 Max) — Stand 21.12.2026

Recherche ausschließlich aus Primärquellen (gfx-rs/wgpu `CHANGELOG.md`, Quelltext `wgpu-types/src/features.rs` und `wgpu-hal/src/metal/adapter.rs` auf trunk = v31, crates.io-Metadaten, Apple-Dokumentation). Abkürzungen: **[C]** wgpu-CHANGELOG (<https://github.com/gfx-rs/wgpu/blob/trunk/CHANGELOG.md>, mit PR-Nummern), **[F]** `wgpu-types/src/features.rs` (<https://github.com/gfx-rs/wgpu/blob/trunk/wgpu-types/src/features.rs>), **[A]** `wgpu-hal/src/metal/adapter.rs` (<https://github.com/gfx-rs/wgpu/blob/trunk/wgpu-hal/src/metal/adapter.rs>), **[W]** Workspace-`Cargo.toml` (<https://github.com/gfx-rs/wgpu/blob/trunk/Cargo.toml>).

## 1. Versionen und API-Brüche

- **Neueste stabile Version: wgpu 31.0.1 (2026-12-04)**, Patch auf 31.0.0 vom selben Tag [C]. MSRV **1.95** [W]; v29 führte die MSRV-Politik „höchstens stable−3" ein und senkte auf 1.87 [C, v29 „MSRV update"].
- **winit:** wgpu pinnt selbst `winit = "0.30.8"` [W]; neueste stabile winit-Version ist **0.30.13** (2026-03-02), 0.31 existiert nur als Beta (0.31.0-beta.5, 2026-12-08) (crates.io-API `winit`). Empfehlung: **winit 0.30.x**.
- Die gefragte Umbenennung `ImageCopyTexture`→`TexelCopyTextureInfo` (+ `ImageCopyBuffer`→`TexelCopyBufferInfo`, `ImageDataLayout`→`TexelCopyBufferLayout`) geschah in **v24.0**; der Alias wurde in v25.0.0 entfernt (Deprecation-Notiz in <https://docs.rs/wgpu/25.0.0/wgpu/type.ImageCopyTexture.html>).

Wichtigste Brüche der letzten sechs Versionen (alle [C], Abschnitt je Version):

| Version | Bruch |
|---|---|
| **31** | `DeviceDescriptor` bekommt `default_queue: QueueDescriptor`; Metal-Surfaces annoncieren `CompositeAlphaMode::PreMultiplied` statt `PostMultiplied` (hartkodiertes PostMultiplied → Validierungsfehler); `TextureViewDescriptor.swizzle` (Feature `TEXTURE_COMPONENT_SWIZZLE`); `Queue::submit` → `Option<SubmissionIndex>`; `TextureDescriptor.texture_binding_view_dimension`; Cargo-Feature `parking_lot` entfällt |
| **30** | `VertexState.buffers` ist jetzt `&[Option<VertexBufferLayout>]`; Integer-Shader-I/O braucht explizites `@interpolate(flat)`; `SurfaceConfiguration.color_space` (HDR, auf Metal inkl. scRGB/PQ/HLG); `SurfaceTexture::present()` → `Queue::present()`; `dispatch`→`dispatch_workgroups[_indirect]`; `TextureUsages::TRANSIENT`→`TRANSIENT_ATTACHMENT` (nur noch mit `LoadOp::Clear`/`DontCare` + `StoreOp::Discard`) |
| **29** | `Surface::get_current_texture` liefert Enum `CurrentSurfaceTexture` statt `Result` (`SurfaceError` weg); `InstanceDescriptor::default()`/`from_env_or_default` entfernt → `new_with[_without]_display_handle[_from_env]` (mit winit: `EventLoop::owned_display_handle`); `PipelineLayoutDescriptor.bind_group_layouts: &[Option<&BindGroupLayout>]`; `DepthStencilState.depth_write_enabled/depth_compare` sind `Option`; `WriteOnly<[u8]>` statt `&mut [u8]` für Map-Writes; `max_inter_stage_shader_components`→`max_inter_stage_shader_variables` |
| **28** | Mesh-Shader-Pipelines (neue Pipeline-Art); `LoadOp::DontCare` nur mit unsafe-Token; `MipmapFilterMode` eigener Typ; Multiview auch auf Metal („vertex amplification") |
| **27** | `EXPERIMENTAL_*`-Features brauchen unsafe-Token `ExperimentalFeatures::enabled()`; `MULTI_DRAW_INDIRECT`-Feature entfernt (jetzt bedingungslos, s. u.); `PollType::Wait` mit Timeout; `as_hal`/Buffer-Mapping-Guards ohne Lifetimes (v26: `as_hal` liefert Guard statt Callback) |
| **26** | `as_hal` → Guard; `Adapter::open_with_callback` (Vulkan); `TextureView::texture()` |

## 2. Feature-Unterstützung auf Metal (M4 Max = Apple9)

Apple-Primärquelle: `MTLGPUFamily.apple9` = „A17, M3, **and M4** GPUs" (<https://developer.apple.com/documentation/metal/mtlgpufamily/apple9>). Status je Feature (Quellen [F]/[A], Abschnitt `features()` in [A]):

| Feature | Metal/M4 Max | Flag / Anmerkung |
|---|---|---|
| Compute | **ja** | Basis-API; Grenzen s. §3 |
| `multi_draw_indirect` | **ja** | seit v27 ohne eigenes Flag, gebunden an Downlevel-`INDIRECT_EXECUTION` (Metal: gesetzt, [A] `capabilities()`); `*_indirect_count` (**MULTI_DRAW_INDIRECT_COUNT**) **nein** (nur DX12/Vulkan, [F]); ab 512 Draws GPU-seitig über Indirect-Command-Buffers, aus mit `STRICT_WEBGPU_COMPLIANCE` [C v31, #9640] |
| `indirect first instance` | **ja** | `INDIRECT_FIRST_INSTANCE`, „Metal on Apple3+ or Mac1+", MSL 1.2+ [F][A] |
| Timestamp-Queries | **Pass-Grenzen ja**, `TIMESTAMP_QUERY` (macOS 11+, `AtStageBoundary`) [A]; `TIMESTAMP_QUERY_INSIDE_ENCODERS`/`_INSIDE_PASSES` **nein auf Apple-GPUs** — laut [F] „Metal (AMD & Intel, not Apple GPUs)" | GPU-Sequenz in ns: Periode 1.0 auf Apple Silicon [A, Kommentar zu `timestamp_period`] |
| Texture-/Binding-Arrays (bindless) | **ja** | `TEXTURE_BINDING_ARRAY`, `SAMPLED_TEXTURE_AND_STORAGE_BUFFER_ARRAY_NON_UNIFORM_INDEXING`, `STORAGE_TEXTURE_ARRAY_NON_UNIFORM_INDEXING`, `PARTIALLY_BOUND_BINDING_ARRAY` (alle: MSL 3.0+ & Argument-Buffer-Tier 2, [A]); `BUFFER_BINDING_ARRAY` (bindless Storage-Buffer, MSL 2.0+, [A]; vollendet in v30 #9081); `UNIFORM_BUFFER_BINDING_ARRAYS` **nein** ([F]: „None") |
| Storage-Texturen read_write | **ja (Tier 2)** | über `MTLReadWriteTextureTier` ([A] `texture_format_capabilities`): auf Apple-Silicon-Tier-2 RW für u. a. `Rgba16Float`, `Rgba8Unorm`, `R32Uint/Sint`, `Rgba32*`; Tier-1-Formate (`R32*`) immer. Freigeschaltet über `TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES` (auf Metal immer an, [A]) |
| 16/32-bit-Float-Filterung | **ja** | `FLOAT32_FILTERABLE` „Metal on macOS or Apple9+" [F]; `Rgba16Float` filterbar + Blend + MSAA nativ [A] |
| `Rgba16Float`/`Rg11b10` als Render-Ziel | **ja / ja** | `Rgba16Float` nativ; `RG11B10UFLOAT_RENDERABLE` auf Metal [F][A] |
| Texturkompression | **ASTC ja** (LDR+HDR: `TEXTURE_COMPRESSION_ASTC[_HDR]`, [F][A]); **BC ja** auf Apple9 („All Apple9 and some Apple7/8", [F]); ETC2 ja ([A] `format_eac_etc`; Detail-Detektion nicht einzeln nachgelesen) | Apple Feature-Set-Tables: <https://developer.apple.com/metal/Metal-Feature-Set-Tables.pdf> |
| Mesh-Shader | **experimentell ja** | `EXPERIMENTAL_MESH_SHADER` (+`_POINTS`) auf Metal ab MSL 3.0 [A][F]; v28: Metal nur über Passthrough-Shader, v30 #8739: „full support for mesh shaders, including in WGSL" [C]. Achtung: [F] (trunk) sagt noch „Naga is only supported on Vulkan, use passthrough" — **Widerspruch Changelog↔Feature-Doku, nicht aufgelöst**; unsafe-Token nötig (v27) |
| Ray-Tracing | **Ray Query: experimentell ja; Pipelines: nein** | [A] setzt `EXPERIMENTAL_RAY_QUERY` (macOS 15+, Apple6+ bzw. `supportsRaytracing`, MSL 2.4+); `EXPERIMENTAL_RAY_TRACING_PIPELINES` in [A] für Metal nicht gesetzt (v31 fügte Pipelines hinzu, Vulkan-zentriert); `@builtin(hit_barycentrics)` nur SPIR-V-Backend [C v31]. **[F] nennt Ray Query „Vulkan only" — die Doku ist hier älter als der Code.** Ob Apple9 Raytracing hardware- oder softwarebeschleunigt (Apples Marketing: M3+ HW-RT), habe ich in keiner Primärquelle geprüft |
| Dual-Source-Blending | **ja** | `DUAL_SOURCE_BLENDING`, Metal MSL 1.2+ [F][A] |
| Konservative Rasterisierung | **nein** | `CONSERVATIVE_RASTERIZATION` nur Vulkan [F] |
| Depth-Clip-Control | **ja** | `DEPTH_CLIP_CONTROL` auf Metal gesetzt ([A] `supports_depth_clip_control`) |
| Push Constants/Immediates | **ja** | klassische wgpu-Push-Constants gibt es nicht mehr; Nachfolger sind **`IMMEDIATES`** (`var<immediate>` in WGSL, `set_immediates` im Pass) — auf Metal immer verfügbar [F][A]; `max_immediate_size` 0x1000 [A] |
| Pipeline-Cache | **nein** | `PIPELINE_CACHE`: „Unimplemented Platforms: DX12, Metal" [F] |
| Subgroups in WGSL | **ja** | `SUBGROUP` + `SUBGROUP_BARRIER` (Compute) auf Metal (simdgroup) [F][A]; Vertex-Stage nur Vulkan; `COMPUTE_PIPELINE_SUBGROUP_SIZE` liefert `threadExecutionWidth` [C v31, #9876] |
| f16 in WGSL | **ja** | `SHADER_F16` (auf Metal immer an) [A]; `enable f16;` |
| `texture_depth_multisampled_2d` | **ja** | WGSL-Basissprache, kein Feature-Flag (<https://www.w3.org/TR/WGSL/#texture-depth-multisampled>); MSAA-Depth-Attachments sind auf Metal verfügbar (msaa-Maske in [A]). Die konkrete naga→MSL-Senke (`depth2d_ms`) habe ich nicht im Quelltext verifiziert |
| MSAA mit 16F | **ja** | `Rgba16Float` mit `msaa_count` [A]; Apple-GPUs: 2/4/8 Samples (`supportsTextureSampleCount`), 16× nur falls Gerät es meldet — **für M4 Max nicht verifiziert** |
| Variable Rate Shading | **nein** | kein entsprechendes wgpu-Feature existiert (nicht in [F]) |
| MetalFX-Upscaling | **nicht integriert, aber erreichbar** | Weg über `as_hal`: `wgpu_hal::metal::Adapter::raw_device`, `Texture::raw_handle`, `Buffer::raw_handle` (v31 #10924), `metal::Queue::add_wait_event`/`add_signal_event` (MTLSharedEvent, v30 #9483), plus `Texture::mark_externally_initialized()` für von außen beschriebene Texturen (v31 #10075) [C]. MetalFX selbst: `MTLFXSpatialScaler`, `MTLFXTemporalScaler`, Frame-Interpolation, macOS 13+ (<https://developer.apple.com/documentation/metalfx>). Aufwand: eigener Wrapper, keine wgpu-Unterstützung |

## 3. Grenzen auf Metal (alle [A], Abschnitte `CapabilitiesQuery`/`capabilities`)

- **Texturgröße:** 2D/1D/Cube 16384 auf Apple9 (32768 erst ab Apple10; M4 Max = Apple9, s. o.); 3D 2048; Array-Layer 2048.
- **Bindings:** Metal-Buffer-Argumenttabelle hat 31 Slots je Funktion (`MAX_BUFFERS = 31`); ohne `STRICT_WEBGPU_COMPLIANCE` werden `max_storage_buffers_per_shader_stage`, `max_uniform_buffers_per_shader_stage`, `max_vertex_buffers` und die kombinierte Grenze `max_buffers_and_acceleration_structures_per_shader_stage` auf **29** gesetzt (v30 #9709) [C/A]. **Sampler: 16 je Stage.** Vertex-Attribute: 31, Stride ≤ 2048. `max_bind_groups`/`max_bindings_per_bind_group`: unbeschränkt (`u32::MAX`).
- **Buffer:** `max_buffer_size` = `MTLDevice.maxBufferLength()` (konkreter Wert auf M4 Max nicht verifiziert — zur Laufzeit abfragen); `max_storage_buffer_binding_size` zusätzlich auf ~4 GiB (u32-Bereich, an 4-Byte-Ausrichtung gekappt) gedeckelt.
- **Compute:** 1024 Threads je Threadgroup (Workgroup-Größe je Achse ≤ 1024), 32 KB Workgroup-Speicher, `max_compute_workgroups_per_dimension` 65535 (0xFFFF); `[[max_total_threads_per_threadgroup]]` wird gesetzt, damit Dispatches nicht stillschlagen.
- **Fragment/MRT:** 8 Color-Attachments, ≤ 64 Bytes/Sample gesamt (Apple4+); 31 Inter-Stage-Variablen; Mesh-Output 256 Vertices/256 Primitive.

## 4. Leistungsfallen auf Apple-GPUs (TBDR)

- **Load/Store-Actions:** Apple rät explizit: rendert der Pass alle Pixel, `MTLLoadAction.dontCare` (vermeidet das Laden des alten Inhalts), sonst `clear` (`load` ist der teuerste Fall) — <https://developer.apple.com/documentation/metal/mtlrenderpassattachmentdescriptor/loadaction>; symmetrisch `MTLStoreAction.dontCare`, wenn der Inhalt nach dem Pass niemanden interessiert — <https://developer.apple.com/documentation/metal/mtlrenderpassattachmentdescriptor/storeaction>. In wgpu: `LoadOp::DontCare` (seit v28, unsafe-Token) und `StoreOp::Discard` konsequent setzen.
- **Tile-Speicher:** `MTLStorageMode.memoryless` existiert „only available on Apple family GPUs"; Apple nennt Depth- und MSAA-Attachments als Standardkandidaten — <https://developer.apple.com/documentation/metal/mtlstoragemode/memoryless>. wgpu-Äquivalent: `TextureUsages::TRANSIENT_ATTACHMENT` (v30) + `LoadOp::Clear` + `StoreOp::Discard`. MSAA-Resolve als Store-Action (`multisampleResolve`) statt separates Kopieren [storeaction-Doku].
- **Alpha-Test/discard:** `discard` erzwingt Spät-Depth und kostet; wgpu bietet `@early_depth_test(force)` → Metal `[[early_fragment_tests]]` (v31 #10625, Metal-Sektion) [C] — für rein alpha-getestete Geometrie nützlich, ändert aber die Depth-Semantik.
- **Depth lesen während Schreiben:** auf Metal nicht möglich — Depth-Formate bekommen in [A] nur `DEPTH_STENCIL_ATTACHMENT`, nie `STORAGE_READ_WRITE`. Visibility-Buffer/Deferred brauchen also einen zweiten Pass.
- **MRT:** 8 Ziele sind erlaubt, aber jede Store-Action schreibt über den Tile-Speicher hinaus; das 64-Bytes/Sample-Deckel [A] begrenzt Breite. Viele 16F-Targets = Bandbreite beim Speichern.
- **Compute↔Render-Wechsel:** Encoder-Wechsel kosten (jeder Pass ein eigener Encoder). Eine Apple-Primärquelle speziell zu Wechselkosten habe ich in diesem Durchgang nicht gefunden — **unbelegt, nur allgemeine Praxis**.
- **Deferred vs. Forward+ vs. Visibility-Buffer:** Apple-Primärquellen geben dazu keine direkte Empfehlung (die alte Best-Practices-Guide ist nicht mehr erreichbar unter der getesteten URL — **unverifiziert**). Ableitung aus den Belegen oben (**Einschätzung, nicht Quelle**): Auf TBDR ist Forward/Forward+ naturgemäß günstig, weil Color+Depth im Tile-Speicher leben und „Deferred" nur dann Vorteile hat, wenn der G-Buffer memoryless/transient bleibt und der Lighting-Pass dieselbe Kachel trifft. Klassisches Deferred mit gespeichertem G-Buffer zahlt mit Load/Store-Bandbreite. Visibility-Buffer ist ohne Bindless sinnlos — auf Metal erst mit Binding-Arrays (§2) und dann immer noch mit ICB-basiertem Material-Dispatch ungewöhnlich; für einen Prototyp die riskanteste Wahl.

## 5. Werkzeuge

- **GPU-Profiling:** `wgpu-profiler` 0.28.0 (2026-07-31, <https://crates.io/crates/wgpu-profiler>) — Timestamp-Query-Scopes; **Achtung: pinnt `wgpu = "30.0.0"`** (Cargo.toml im Repo), für wgpu 31 ist noch keine Release erschienen. Auf Apple-GPUs wegen §2 nur Pass-Grenzen-Queries. Xcode Metal Debugger/Instruments: wgpu setzt HAL-Labels auf alle Metal-Objekte; `InstanceFlags::DISCARD_HAL_LABELS` schaltet sie ab (v31 #10308), Debug-Marker/Gruppen wandern seit v31 auch durch Render-Bundles — GPU-Capture in Xcode zeigt benannte Encoder [C]. `MTLCaptureManager` ist im Metal-Backend angebunden (objc2-Metal-Features in [W]).
- **Shader-Hot-Reload:** kein eingebautes wgpu-Feature. naga übersetzt WGSL bei `create_shader_module`; üblicher Weg: Datei beobachten, Modul + Pipelines neu bauen (**keine Primärquelle, Praxisbeschreibung**).
- **WGSL-Module/Imports:** **naga_oil 0.23.0** (2026-07-14, jetzt in der bevyengine-Organisation, <https://crates.io/crates/naga_oil>) arbeitet auf naga-IR und **pinnt `naga = "30"`** — passt also zu wgpu 30, für wgpu 31 (naga 31) fehlt noch eine Release. **WESL** (`wesl`-Crate 0.6.0, 2026-10-04, <https://crates.io/crates/wesl>, Repo webgpu-tools/wesl-rs) kompiliert Import-/Paket-Syntax zu Standards-WGSL, ist damit von der wgpu-Version entkoppelt; 0.x, MSRV 1.97.1, breaking changes sind zu erwarten. Bevy nutzt naga_oil produktiv (8,2 Mio. Downloads); WESL ist jünger, entwickelt sich aber schnell (14 Releases seit Feb. 2025, crates.io).

## 6. Empfehlung für den Prototyp

**Voraussetzen (stabil auf M4 Max):** Compute, `multi_draw_indirect` (ohne count), `INDIRECT_FIRST_INSTANCE`, `SHADER_F16`, Subgroups, `TEXTURE_BINDING_ARRAY` + non-uniform-Indexierung (bindless light), Read-Write-Storage-Texturen der Tier-2-Formate, ASTC (+BC für Austausch-Assets), `Rgba16Float`/`Rg11b10Ufloat`-Targets, `FLOAT32_FILTERABLE`, Dual-Source-Blending, Immediates (statt Push-Constants-Denken), `DEPTH_CLIP_CONTROL`, `TRANSIENT_ATTACHMENT` + `StoreOp::Discard` (TBDR-Disziplin), Timestamp-Queries auf Pass-Grenzen.

**Meiden oder erst spät:** Ray-Query (experimentell, unsafe-Token, Doku-/Code-Widerspruch, Aufräumbarkeit unklar), Mesh-Shader (experimentell, unsafe-Token, Widerspruch zwischen Changelog und Feature-Doku zur WGSL-Nutzung auf Metal), `MULTI_DRAW_INDIRECT_COUNT` (auf Metal nicht verfügbar), konservative Rasterisierung, Pipeline-Cache, VRS, 16× MSAA, Uniform-Buffer-Binding-Arrays, `TIMESTAMP_QUERY_INSIDE_*` (Apple-GPUs nicht), MetalFX via `as_hal` (machbar, aber Eigenbau mit signifikantem Integrationsaufwand).

Nicht in Primärquellen verifiziert (zusätzlich zu den markierten Stellen): `maxBufferLength` des M4 Max, 16×-MSAA-Verfügbarkeit, HW- vs. SW-Raytracing auf Apple9, konkrete Kosten von Compute↔Render-Wechseln, die Forward-vs-Deferred-Empfehlung als solche.
