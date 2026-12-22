//! Rohe C-ABI, Zeile für Zeile `simbridge/include/river_sim_bridge.h`.
//! Vertrag und Einheiten stehen dort.

use std::ffi::{c_char, c_void};

/// Undurchsichtiges Handle (`RSBWorld`).
#[repr(C)]
pub struct RsbWorld {
    _opaque: [u8; 0],
}

pub const RSB_OK: i32 = 0;
pub const RSB_ABI_VERSION: i32 = 1;

unsafe extern "C" {
    pub fn rsb_abi_version() -> i32;
    pub fn rsb_last_error(buffer: *mut c_char, capacity: i64) -> i64;
    pub fn rsb_create(seed: u32, n: i32, settle_years: f64) -> *mut RsbWorld;
    pub fn rsb_open(path: *const c_char) -> *mut RsbWorld;
    pub fn rsb_destroy(world: *mut RsbWorld);
    pub fn rsb_generate(world: *mut RsbWorld, seed: u32, settle_years: f64) -> i32;
    pub fn rsb_step(world: *mut RsbWorld, years: f64) -> i32;
    pub fn rsb_begin_step(world: *mut RsbWorld, years: f64) -> i32;
    pub fn rsb_step_ready(world: *const RsbWorld) -> i32;
    pub fn rsb_step_in_flight(world: *const RsbWorld) -> i32;
    pub fn rsb_finish_step(world: *mut RsbWorld) -> i32;
    pub fn rsb_brush(world: *mut RsbWorld, tool: i32, x: f64, z: f64, radius: f64, strength: f64, target: f64) -> i32;
    pub fn rsb_recompute_flow(world: *mut RsbWorld) -> i32;
    pub fn rsb_save(world: *mut RsbWorld, path: *const c_char) -> i64;
    pub fn rsb_load(world: *mut RsbWorld, path: *const c_char) -> i32;
    pub fn rsb_saved_grid_size(path: *const c_char) -> i32;
    pub fn rsb_saved_world_size(path: *const c_char) -> f64;
    pub fn rsb_seed(world: *const RsbWorld) -> u32;
    pub fn rsb_year(world: *const RsbWorld) -> f64;
    pub fn rsb_grid_size(world: *const RsbWorld) -> i32;
    pub fn rsb_world_size(world: *const RsbWorld) -> f64;
    pub fn rsb_cell_size(world: *const RsbWorld) -> f64;
    pub fn rsb_sea_level(world: *const RsbWorld) -> f64;
    pub fn rsb_height_floor(world: *const RsbWorld) -> f64;
    pub fn rsb_height_ceiling() -> f64;
    pub fn rsb_height_scale() -> f64;
    pub fn rsb_fingerprint(world: *const RsbWorld, out: *mut u64) -> i32;
    pub fn rsb_prepare_frame(world: *mut RsbWorld) -> i32;
    pub fn rsb_field_count() -> i32;
    pub fn rsb_field_info(
        index: i32,
        name: *mut *const c_char,
        element: *mut i32,
        components: *mut i32,
        is_grid: *mut i32,
    ) -> i32;
    pub fn rsb_read_field(world: *const RsbWorld, name: *const c_char, buffer: *mut c_void, capacity: i64) -> i64;
}
