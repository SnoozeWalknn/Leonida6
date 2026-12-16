//! Live player & world mods for the F10 Mods tab (`larp_game::hooks::{Money, Trainer}`).
//!
//! Every engine call runs strictly on the title's main update thread (drained
//! inside `settings_asked`) and every target function's entry bytes are verified
//! at startup before arming.

use std::collections::HashMap;
use std::ffi::c_void;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{LazyLock, Mutex, OnceLock};

use larp_game::hooks::{Function, Money, Trainer};

/// Lowercase JOAAT hash matching RAGE `atStringHash`.
pub const fn joaat_lower(s: &str) -> u32 {
    let bytes = s.as_bytes();
    let mut h = 0u32;
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i].to_ascii_lowercase();
        h = h.wrapping_add(b as u32);
        h = h.wrapping_add(h << 10);
        h ^= h >> 6;
        i += 1;
    }
    h = h.wrapping_add(h << 3);
    h ^= h >> 11;
    h = h.wrapping_add(h << 15);
    h
}

/// The title's own weather type names for each of our 8 presets, best first. The first 15
/// `CWeatherType` entries are the base types, each named by the JOAAT hash at its `+0x00`
/// (matched against the live table: 0 HIGHPRESSURE, 1 SUNNY, 2 MISTY, 3 FOG, 4 CLOUDS,
/// 5 OVERCAST, 6 OVERCASTDARK, 7 DRIZZLE, 8 RAIN, 9 THUNDER, 10 THUNDERSTORM, 11 HURRICANE,
/// 12 SHOWER, 13 HAIL, 14 SANDSTORM); the rest are variants of them. A name is looked up in
/// the table itself first ([`presets_by_table_hash`]): `CWeather::LookupWeatherIndexByHash`
/// (`0x1CD5210`) resolves the alias table `[0xAB45ED8]` to variants whose own rain and fog
/// are 0 (RAIN to #36, DRIZZLE to #40, FOG to #24), and is only a fallback.
const WEATHER_PRESET_NAMES: [&[&str]; 8] = [
    &["SUNNY", "HIGHPRESSURE"],
    &["CLOUDS"],
    &["OVERCAST", "OVERCASTDARK"],
    &["FOG", "MISTY"],
    &["DRIZZLE", "SHOWER"],
    &["RAIN"],
    &["THUNDERSTORM", "THUNDER"],
    &["HURRICANE"],
];

/// For each preset, the first of its names whose hash is an entry of the weather table
/// (`hashes[i]`, entry `i`'s name hash), never one entry for two presets.
fn presets_by_table_hash(hashes: &[u32]) -> [Option<u32>; 8] {
    let mut out = [None; 8];
    for (slot, names) in WEATHER_PRESET_NAMES.iter().enumerate() {
        out[slot] = names.iter().find_map(|&name| {
            let hash = joaat_lower(name);
            let idx = hashes.iter().position(|&h| h == hash)? as u32;
            (!out.contains(&Some(idx))).then_some(idx)
        });
    }
    out
}

/// JOAAT hash of the title's cash/currency inventory item.
const CASH_ITEM_HASH: u32 = 0x7C40_7083;
/// Pickup/award add-item reason hash (triggers the title's HUD/audio feedback for cash).
const CASH_ADD_REASON: u32 = 0x518E_5C1C;
/// Silent clothing/inventory reason hash (verified at `0x27C_6FF7` & `0x27C_6F0E`); avoids
/// flooding HUD feed notifications and exhausting UI databinding pool `[0x148FDCA48]` during
/// bulk item grants/removals.
const SILENT_ITEM_REASON: u32 = 0x058D_61C1;
/// Default inventory slot hash (`JOAAT("SLOTID_NONE")`) passed to `CInventory::RemoveItem`
/// (`0x2EC_18F0`, verified at `0x2ED_7155`).
const DEFAULT_REMOVE_SLOT_HASH: u32 = 0xA121_2100;
/// `CUnlockManager` hash for the Wardrobe restriction flag (verified at `0x277_34E0..0x277_3C05`):
/// when bit `0x02` (`UNLOCKED`) is set on this hash, `PopulateWardrobeCollection` (`0x277_2770`)
/// discards the player's full `WARDROBE` container (`[inv + 0x90]`) and restricts it to only the
/// starter/mission subset (`0x18A9_3C8A` / `0x78A1_6518`). Must NEVER be set by unlock sweeps.
const UNLOCK_WARDROBE_RESTRICT: u32 = 0xFB48_8E67;
/// Verified protagonist gender clothing tags in `CItemInfo + 0x30/+0x38`
/// (verified at `0x2F7_FD07`, `0x2F7_FD25`, `0x2F8_0035`, `0x24B_11FD`, `0x24B_1210`).
const TAG_CLOTHING_FEMALE: u32 = 0xBA83_522E;
const TAG_CLOTHING_MALE: u32 = 0x207E_C4AF;

// Verified CItemDatabase item_type hashes (JOAAT verified against live CItemDatabase scan).
const ITEM_TYPE_CLOTHING: u32 = 0xC228_6F01; // JOAAT("CLOTHING") — 4,859 entries
const ITEM_TYPE_COSMETIC: u32 = 0xB9B4_0A57; // JOAAT("COSMETIC") — 1,452 entries (hair, beard, makeup, tattoos)
const ITEM_TYPE_WEAPON: u32 = 0xE68A_4A98; // JOAAT("WEAPON")
const ITEM_TYPE_AMMO: u32 = 0x125B_4637; // JOAAT("AMMO")

// Verified category / slot JOAAT hashes (from `0x0D55336`, `0x27B85A3`, `0x276636B`, `0x2635A40`).
const SLOT_HAIR: u32 = 0x864B_03AE; // JOAAT("HAIR")
const SLOT_BEARD: u32 = 0x44D2_709F; // JOAAT("BEARD")
const SLOT_PLCLTH_HAIR: u32 = 0xECF9_8EA0; // JOAAT("PlClthHair")
const SLOT_PLCLTH_OUTFIT: u32 = 0xDC54_6A40; // JOAAT("PlClthOutfit")
const SLOT_PLCLTH_TOPS: u32 = 0xFFC6_7501; // JOAAT("PlClthTops")
const SLOT_PLCLTH_BOTTOMS: u32 = 0x43A6_C414; // JOAAT("PlClthBottoms")
const SLOT_PLCLTH_FEET: u32 = 0x51F8_D7D9; // JOAAT("PlClthFeet")
const SLOT_PLCLTH_ACCS: u32 = 0x8012_F367; // JOAAT("PlClthAccs")
const SLOT_PLCLTH_HEAD: u32 = 0xAABE_8B83; // JOAAT("PlClthHead")
const SLOT_PLCLTH_COSMETICS: u32 = 0xCCA9_BF91; // JOAAT("PlClthCosmetics")
const SLOT_OUTFIT: u32 = 0x410B_21A2; // JOAAT("OUTFIT")
const SLOT_HAT: u32 = 0x973D_E809; // JOAAT("HAT")
const SLOT_MASK: u32 = 0xFAF8_F32F; // JOAAT("MASK")
const SLOT_GLASSES: u32 = 0x05CB_9F45; // JOAAT("GLASSES")
const SLOT_SHOES: u32 = 0xD7C6_BADD; // JOAAT("SHOES")

const WEARABLE_SLOTS: [u32; 13] = [
    SLOT_OUTFIT,
    SLOT_PLCLTH_OUTFIT,
    SLOT_PLCLTH_TOPS,
    SLOT_PLCLTH_BOTTOMS,
    SLOT_PLCLTH_FEET,
    SLOT_PLCLTH_ACCS,
    SLOT_PLCLTH_HEAD,
    SLOT_PLCLTH_COSMETICS,
    SLOT_HAT,
    SLOT_MASK,
    SLOT_GLASSES,
    SLOT_SHOES,
    SLOT_PLCLTH_HAIR,
];

/// Items granted/removed per paced main-thread batch during bulk unlocks/reverts.
/// Paced at 8 items every 2 frames so async inventory transactions and UI databinding pools
/// (`[0x148FDCA48]`, `[0x147ED1608]`) drain cleanly without exhausting.
const BULK_GRANT_PER_FRAME: usize = 8;
const BULK_REMOVE_PER_FRAME: usize = 8;
const BULK_STEP_FRAME_STRIDE: u32 = 2;
/// Maximum frames to probe ground collision during waypoint/saved teleport before landing safely.
const TELEPORT_PROBE_HEIGHTS: [f32; 9] = [850.0, 600.0, 400.0, 260.0, 160.0, 90.0, 45.0, 20.0, 5.0];
const TELEPORT_FRAMES_PER_PROBE: u32 = 3;

/// Built-in cheat vehicle 64-bit model hashes from the title's `CHEAT7..CHEAT15` handlers.
pub const CHEAT_VEHICLES: [u64; 8] = [
    0x1D27_91CE_E56C_976B,
    0x3B9B_283A_5603_D341,
    0x4E86_41A5_68EE_2D15,
    0x71C4_65A1_4056_5342,
    0xC39F_87F8_ECBD_A3FB,
    0x76E8_A9BA_E0C0_7D92,
    0x53B4_CEE6_BF57_A0AC,
    0x10D3_23D5_55AC_74DB,
];

/// Strip club & dance club teleport presets cycled by the F10 Mods menu
/// (verified GTA VI 1.0.2.1 street-level entrance coords from `world_poi_catalog.hpp`).
pub const STRIP_CLUB_DESTS: [(&str, f32, f32, f32); 3] = [
    ("Jack of Hearts", -699.8, 1193.3, 4.1),
    ("NINE1NINE", -667.6, 471.5, 3.7),
    ("Delights Cabaret", -6378.7, 3579.2, 8.1),
];

/// Time-of-day quick presets cycled by the F10 Mods menu.
pub const TIME_PRESETS: [(&str, i32, i32); 4] = [
    ("Dawn (06:00)", 6, 0),
    ("Noon (12:00)", 12, 0),
    ("Sunset (18:30)", 18, 30),
    ("Midnight (00:00)", 0, 0),
];

/// In-game clock speed multipliers cycled by the F10 Mods menu.
pub const CLOCK_SPEEDS: [f32; 4] = [1.0, 0.25, 5.0, 20.0];

/// Simulation slow-motion presets (`MISC::SET_TIME_SCALE`).
pub const GAME_SPEEDS: [(&str, f32); 4] = [
    ("1x (Normal)", 1.0),
    ("0.5x (Slow-Mo)", 0.5),
    ("0.25x (Bullet Time)", 0.25),
    ("0.1x (Matrix)", 0.1),
];

/// Named weather presets dynamically matched from the live 168-entry `CWeatherType` table.
pub const WEATHER_PRESETS: [&str; 8] = [
    "Sunny",
    "Partly Cloudy",
    "Overcast",
    "Foggy",
    "Light Rain",
    "Heavy Rain",
    "Thunderstorm",
    "Hurricane",
];

/// Road wetness / puddle override presets (`< 0.0` = automatic weather wetness).
pub const RAIN_PRESETS: [(&str, f32); 4] = [
    ("Auto", -1.0),
    ("Dry (0%)", 0.0),
    ("Damp (50%)", 0.5),
    ("Soaked (100%)", 1.0),
];

/// Crowd / traffic population density presets (via `crate::population`).
pub const DENSITY_PRESETS: [(&str, f32); 4] = [
    ("100% (Normal)", 1.0),
    ("0% (Empty)", 0.0),
    ("25% (Light)", 0.25),
    ("150% (Busy)", 1.5),
];

/// Frames to wait after async engine updates (inventory txn / wanted commit) before re-reading status.
const ASYNC_REFRESH_FRAMES: u32 = 15;
/// Maximum frames to wait for a requested cheat vehicle model to stream off disk.
const VEHICLE_STREAM_TIMEOUT_FRAMES: u32 = 240;
/// Frames to keep the model streaming handle pinned after `spawn_cheat_vehicle` starts async creation.
const VEHICLE_POST_SPAWN_HOLD_FRAMES: u32 = 25;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct DateTime {
    weekday: i32,
    day: i32,
    month: i32,
    year: i32,
    hour: i32,
    minute: i32,
    second: i32,
    ms: i32,
}

const _: () = assert!(std::mem::size_of::<DateTime>() == 32);

#[repr(C)]
#[derive(Clone, Copy)]
struct CycleEntry {
    hash: u32,
    day_of_year: i32,
    days: *const u32,
    count: u16,
    capacity: u16,
    _pad: [u8; 16],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct SetEntry {
    hash: u32,
    _pad0: u32,
    cycles: *const CycleEntry,
    count: u16,
    capacity: u16,
    _pad1: u32,
}

const _: () = assert!(std::mem::size_of::<CycleEntry>() == 40);
const _: () = assert!(std::mem::size_of::<SetEntry>() == 24);

/// 16-byte aligned 4-float vector required by title functions using `vmovaps`.
#[repr(C, align(16))]
#[derive(Clone, Copy, Default)]
struct Vec4Aligned([f32; 4]);

/// 16-byte aligned script entity handle (`[u64; 2]`).
#[repr(C, align(16))]
#[derive(Clone, Copy, Default)]
struct ScriptHandle([u64; 2]);

impl ScriptHandle {
    fn is_valid(self) -> bool {
        self.0[0] != 0
    }
}

const _: () = assert!(std::mem::size_of::<Vec4Aligned>() == 16);
const _: () = assert!(std::mem::align_of::<Vec4Aligned>() == 16);
const _: () = assert!(std::mem::size_of::<ScriptHandle>() == 16);
const _: () = assert!(std::mem::align_of::<ScriptHandle>() == 16);

#[repr(C)]
#[derive(Clone, Copy)]
struct UnlockSlot {
    hash: u32,
    _pad: u32,
    state_ptr: *mut u8,
}

const _: () = assert!(std::mem::size_of::<UnlockSlot>() == 16);

type GetLocalInventoryFn = unsafe extern "system" fn() -> *mut c_void;
type AddItemFn = unsafe extern "system" fn(*mut c_void, *mut u32, u32, i64, u32, *const u8);
type RemoveItemFn = unsafe extern "system" fn(*mut c_void, *mut u32, u32, i64, u32, u32, *const u8, u32);
type GetCashFn = unsafe extern "system" fn() -> i64;
type IsPedDeadFn = unsafe extern "system" fn(u32) -> u8;
type PedVoidFn = unsafe extern "system" fn(*mut c_void);
type PedBoolFn = unsafe extern "system" fn(*mut c_void) -> u8;
type PedU8Fn = unsafe extern "system" fn(*mut c_void, u8);
type HandlePtrFn = unsafe extern "system" fn(u32) -> *mut u8;
type PtrVoidFn = unsafe extern "system" fn(*mut u8);
type SetWantedFn = unsafe extern "system" fn(*mut c_void, u32, u8, u8, u8);
type SetWeatherNowFn = unsafe extern "system" fn(u32, u32);
type LookupWeatherByHashFn = unsafe extern "system" fn(u32) -> u32;
type SetWeatherSeasonIdxFn = unsafe extern "system" fn(u32, u32);
type LookupModelFn = unsafe extern "system" fn(u64, *mut u32, u32) -> *mut c_void;
type RequestModelFn = unsafe extern "system" fn(*mut u16, u32) -> *mut u16;
type HasModelLoadedFn = unsafe extern "system" fn(*mut u16) -> u8;
type ReleaseModelReqFn = unsafe extern "system" fn(*mut u16);
type SpawnVehicleFn = unsafe extern "system" fn(u64);
type SetTimeScaleFn = unsafe extern "system" fn(f32);
type ClearWeatherFn = unsafe extern "system" fn() -> u64;
type MutexFn = unsafe extern "system" fn(usize);
type AddSecondsFn = unsafe extern "system" fn(*mut DateTime, i32) -> u64;
type PlayerPedHandleFn = unsafe extern "system" fn(*mut ScriptHandle);
type EntityToHandleFn = unsafe extern "system" fn(*mut c_void, *mut ScriptHandle, u32);
type HandleBoolFn = unsafe extern "system" fn(*const ScriptHandle, u8);
type SetMaxWantedFn = unsafe extern "system" fn(u32);
type IsWaypointActiveFn = unsafe extern "system" fn() -> u8;
type GetWaypointCoordsFn = unsafe extern "system" fn(*mut Vec4Aligned);
type GetEntityCoordsFn = unsafe extern "system" fn(*mut Vec4Aligned, *const ScriptHandle, u8);
type GetEntityForwardFn = unsafe extern "system" fn(*mut Vec4Aligned, *const ScriptHandle);
type SetEntityCoordsFn = unsafe extern "system" fn(*const ScriptHandle, *const Vec4Aligned, u8, u8, u8, u8, f32);
type RequestCollisionFn = unsafe extern "system" fn(*const Vec4Aligned);
type GetGroundZFn = unsafe extern "system" fn(*const Vec4Aligned, *mut f32, *mut Vec4Aligned) -> u8;
type EquipInventoryItemFn = unsafe extern "system" fn(*mut c_void, *mut u32, *mut u8, u8, u32);
type EquipInventoryItemMirrorFn = unsafe extern "system" fn(*mut u32, *mut c_void, *mut u8, u32);
type ItemDbKeyValidFn = unsafe extern "system" fn(u32) -> u8;
type U32ToU8Fn = unsafe extern "system" fn(u32) -> u8;
type U32ToU32Fn = unsafe extern "system" fn(u32) -> u32;
type GetInvByIdFn = unsafe extern "system" fn(*mut c_void, u32) -> *mut c_void;
type LookupApparelDbFn = unsafe extern "system" fn(u8, u32) -> *const u8;

struct MoneyTargets {
    get_local_inventory: GetLocalInventoryFn,
    add_item: AddItemFn,
    remove_item: RemoveItemFn,
    get_local_wallet_cash: GetCashFn,
    get_local_bank_cash: GetCashFn,
    get_local_total_cash: GetCashFn,
    invalid_txn_id_ptr: *const u32,
}

struct TrainerTargets {
    local_player_ped_ptr: *const *mut c_void,
    local_player_vehicle_ptr: *const *mut c_void,
    spawn_blocked_flag_ptr: *const u8,
    weather_count_ptr: *const u32,
    weather_types_ptr: *const *const u8,
    weather_prev_type_ptr: *const u32,
    weather_override_type_ptr: *mut u32,
    weather_release_dur_ptr: *mut u32,
    weather_release_pending_ptr: *mut u8,
    weather_hold_until_ptr: *mut u32,
    weather_live_rain_ptr: *const f32,
    rain_level_override_ptr: *mut f32,
    wetness_override_ptr: *mut f32,
    weather_sets_ptr: *const *const SetEntry,
    weather_set_count_ptr: *const u16,
    active_cycle_idx_ptr: *const u32,
    active_season_idx_ptr: *const u32,
    is_ped_dead: IsPedDeadFn,
    heal_ped: PedVoidFn,
    refill_armor: PedVoidFn,
    get_stamina_comp: HandlePtrFn,
    repair_vehicle: PedVoidFn,
    get_veh_parts: HandlePtrFn,
    repair_veh_part: PtrVoidFn,
    get_wanted: HandlePtrFn,
    lower_wanted: PedVoidFn,
    raise_wanted: PedVoidFn,
    set_wanted: SetWantedFn,
    set_weather_now_persist: SetWeatherNowFn,
    lookup_weather_by_hash: LookupWeatherByHashFn,
    set_weather_cycle_season_idx: SetWeatherSeasonIdxFn,
    lookup_model: LookupModelFn,
    request_model: RequestModelFn,
    has_model_loaded: HasModelLoadedFn,
    release_model_req: ReleaseModelReqFn,
    spawn_cheat_vehicle: SpawnVehicleFn,
    set_time_scale: SetTimeScaleFn,
    lock_mutex: MutexFn,
    unlock_mutex: MutexFn,
    clear_forced_weather: ClearWeatherFn,
    add_seconds: AddSecondsFn,
    player_ped_handle: PlayerPedHandleFn,
    entity_to_script_handle: EntityToHandleFn,
    set_entity_invincible: HandleBoolFn,
    #[allow(dead_code)]
    set_physical_invincible: PedU8Fn,
    set_max_wanted_level: SetMaxWantedFn,
    clear_pursuit: PedU8Fn,
    is_waypoint_active: IsWaypointActiveFn,
    get_waypoint_coords: GetWaypointCoordsFn,
    get_entity_coords: GetEntityCoordsFn,
    get_entity_forward_vector: GetEntityForwardFn,
    set_entity_coords: SetEntityCoordsFn,
    request_collision_at_coord: RequestCollisionFn,
    get_ground_z_and_normal: GetGroundZFn,
    freeze_entity_position: HandleBoolFn,
    set_ped_infinite_ammo_all: HandleBoolFn,
    set_ped_infinite_ammo_clip: HandleBoolFn,
    refill_current_weapon_ammo: PedBoolFn,
    #[allow(dead_code)]
    equip_inventory_item: EquipInventoryItemFn,
    equip_inventory_item_mirror: EquipInventoryItemMirrorFn,
    #[allow(dead_code)]
    item_db_has_tag: ItemDbKeyValidFn,
    has_mirror_inv: U32ToU8Fn,
    get_mirror_inv_id: U32ToU32Fn,
    get_inventory_by_id: GetInvByIdFn,
    lookup_apparel_db: LookupApparelDbFn,
    get_ped_info_comp: HandlePtrFn,
    inv_manager_ptr: *const *mut c_void,
    model_hash_table_ptr: *const u8,
    unlock_manager_ptr: *const *mut u8,
    item_database_ptr: *const *const u8,
    script_mutex_addr: usize,
    clock_ptr: *mut DateTime,
    clock_paused_ptr: *mut u8,
    clock_time_scale_ptr: *mut f32,
    freeze_weather_ptr: *mut u8,
}

// SAFETY: pointers refer to immutable code/globals inside the mapped title image
// and are only invoked on the title's main update thread from `tick()`.
unsafe impl Send for MoneyTargets {}
unsafe impl Sync for MoneyTargets {}
unsafe impl Send for TrainerTargets {}
unsafe impl Sync for TrainerTargets {}

static MONEY_TARGETS: OnceLock<MoneyTargets> = OnceLock::new();
static TRAINER_TARGETS: OnceLock<TrainerTargets> = OnceLock::new();

static WORK_PENDING: AtomicBool = AtomicBool::new(false);
static PENDING_ADD: AtomicI64 = AtomicI64::new(0);
static PENDING_ACTIONS: AtomicU32 = AtomicU32::new(0);
static DELAYED_REFRESH_FRAMES: AtomicU32 = AtomicU32::new(0);
static SPAWN_ACTIVE: AtomicBool = AtomicBool::new(false);
static TELEPORT_ACTIVE: AtomicBool = AtomicBool::new(false);
static GRANT_ACTIVE: AtomicBool = AtomicBool::new(false);
static REMOVE_ACTIVE: AtomicBool = AtomicBool::new(false);
static TICK_COUNTER: AtomicU32 = AtomicU32::new(0);
static GENERATION: AtomicU64 = AtomicU64::new(0);

// Live toggle flags (zero overhead when all false).
static GOD_MODE: AtomicBool = AtomicBool::new(false);
static NEVER_WANTED: AtomicBool = AtomicBool::new(false);
static VEH_GOD_MODE: AtomicBool = AtomicBool::new(false);
static UNLIMITED_AMMO: AtomicBool = AtomicBool::new(false);
static UNLOCK_ALL_MODE: AtomicBool = AtomicBool::new(false);
static GIVE_ALL_WEAPONS: AtomicBool = AtomicBool::new(false);
static UNLOCK_ALL_CLOTHES: AtomicBool = AtomicBool::new(false);
static FREEZE_CLOCK: AtomicBool = AtomicBool::new(false);
static FREEZE_WEATHER: AtomicBool = AtomicBool::new(false);
static CASH_ADDED_TOTAL: AtomicI64 = AtomicI64::new(0);
static LIVE_INVS_LOGGED: AtomicBool = AtomicBool::new(false);
static WARDROBE_RESTRICT_LOGGED: AtomicBool = AtomicBool::new(false);

// Cycling indices for presets / spawner / live appearance cyclers.
static TIME_PRESET_IDX: AtomicUsize = AtomicUsize::new(0);
static CLOCK_SPEED_IDX: AtomicUsize = AtomicUsize::new(0);
static GAME_SPEED_IDX: AtomicUsize = AtomicUsize::new(0);
static WEATHER_PRESET_IDX: AtomicUsize = AtomicUsize::new(0);
static WEATHER_PRESET_ACTIVE: AtomicBool = AtomicBool::new(false);
static SEASON_OVERRIDDEN: AtomicBool = AtomicBool::new(false);
static WEATHER_PRESET_MAP: OnceLock<[Option<u32>; 8]> = OnceLock::new();
static SPAWNABLE_VEHICLES: OnceLock<Vec<u64>> = OnceLock::new();
static RAIN_PRESET_IDX: AtomicUsize = AtomicUsize::new(0);
static CROWD_PRESET_IDX: AtomicUsize = AtomicUsize::new(0);
static TRAFFIC_PRESET_IDX: AtomicUsize = AtomicUsize::new(0);
static VEHICLE_SPAWN_IDX: AtomicUsize = AtomicUsize::new(0);
static HAIR_STYLE_IDX: AtomicUsize = AtomicUsize::new(0);
static BEARD_STYLE_IDX: AtomicUsize = AtomicUsize::new(0);
static WEARABLE_IDX: AtomicUsize = AtomicUsize::new(0);
static ITEM_DB_LOGGED: AtomicBool = AtomicBool::new(false);
/// Tracks the last vehicle's validated 16-byte script handle we set invincibility on
/// (never a raw `CVehicle*`, avoiding UAF if the previous vehicle despawned).
static LAST_INVINCIBLE_VEH: Mutex<Option<ScriptHandle>> = Mutex::new(None);

#[derive(Clone, Copy, PartialEq, Eq)]
enum SpawnPhase {
    Streaming,
    PostSpawnHold,
}

struct PendingVehicleSpawn {
    req: [u16; 4],
    hash: u64,
    slot: usize,
    total: usize,
    model_idx: u32,
    phase: SpawnPhase,
    frames_waited: u32,
    frames_left: u32,
}

struct PendingTeleport {
    label: &'static str,
    target_x: f32,
    target_y: f32,
    fallback_z: f32,
    /// When `Some(z)`, warp directly to that exact Z after collision settles (saved position).
    exact_z: Option<f32>,
    probe_idx: usize,
    frames_at_probe: u32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum EquipAfterGrant {
    None,
    Hair,
    Beard,
    Wearable,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum GrantKind {
    Clothes,
    Weapons,
}

struct PendingItemGrant {
    label: &'static str,
    kind: GrantKind,
    items: Vec<(u32, i64)>,
    cursor: usize,
    accepted: usize,
    mirror_accepted: usize,
    equip_after: EquipAfterGrant,
    /// Frames remaining after the last `AddItem` batch so async transactions commit before equip.
    post_wait_frames: u32,
}

struct PendingItemRemove {
    label: &'static str,
    /// `(inv_id, item_hash, quantity)` entries granted earlier this session to remove via `RemoveItem`.
    items: Vec<(u32, u32, i64)>,
    cursor: usize,
    removed: usize,
}

/// Only accessed on the title's main update thread inside `tick()`.
static PENDING_SPAWN: Mutex<Option<PendingVehicleSpawn>> = Mutex::new(None);
static PENDING_TELEPORT: Mutex<Option<PendingTeleport>> = Mutex::new(None);
static PENDING_GRANT: Mutex<Option<PendingItemGrant>> = Mutex::new(None);
static PENDING_REMOVE: Mutex<Option<PendingItemRemove>> = Mutex::new(None);
static SAVED_POS: Mutex<Option<[f32; 3]>> = Mutex::new(None);
static STRIP_CLUB_IDX: AtomicUsize = AtomicUsize::new(0);
static ORIG_SEASON: Mutex<Option<(u32, u32)>> = Mutex::new(None);
/// Exact `(inv_id, item_hash, qty)` entries added by our clothes/weapons toggles this session,
/// so toggling OFF or pressing "Reset all mods" removes only what we added.
static GRANTED_CLOTHES: LazyLock<Mutex<Vec<(u32, u32, i64)>>> = LazyLock::new(|| Mutex::new(Vec::new()));
static GRANTED_WEAPONS: LazyLock<Mutex<Vec<(u32, u32, i64)>>> = LazyLock::new(|| Mutex::new(Vec::new()));
/// The `CUnlockManager` state bits our sweeps set, by the entry's hash: what turning Unlock All
/// Mode off takes back. Keyed by hash, not by the state's address, which a save load can move.
static UNLOCK_ADDED: LazyLock<Mutex<HashMap<u32, u8>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
/// The `CUnlockManager` restriction bits our sweeps cleared (such as `UNLOCK_WARDROBE_RESTRICT`
/// `0xFB48_8E67`), so toggling OFF or resetting all mods restores them verbatim.
static UNLOCK_CLEARED: LazyLock<Mutex<HashMap<u32, u8>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
/// Set once this run's saves are copied aside ([`back_up_saves_once`]).
static SAVES_BACKED_UP: AtomicBool = AtomicBool::new(false);

/// Copies the title's saves to `saves-before-mods-<UTC time>` beside them, once a run, before
/// the first mod that changes what a save keeps (cash, items, unlocks, the season). Copying that
/// folder back over `saves` with the game closed takes every such change back, whatever the
/// title saved since (`larp-vs-leonida6\restore-saves.ps1`).
fn back_up_saves_once() {
    if SAVES_BACKED_UP.swap(true, Ordering::AcqRel) {
        return;
    }
    let saves = crate::runtime::title().saves();
    if !saves.is_dir() {
        SAVES_BACKED_UP.store(false, Ordering::Release);
        return;
    }
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let dest = saves.with_file_name(format!("saves-before-mods-{}", utc_stamp(secs)));
    match copy_dir(&saves, &dest) {
        Ok(files) => tracing::info!(dest = %dest.display(), files, "trainer: saves backed up before the first lasting mod"),
        Err(e) => {
            SAVES_BACKED_UP.store(false, Ordering::Release);
            tracing::warn!(dest = %dest.display(), error = %e, "trainer: saves not backed up");
        }
    }
}

/// Copies the tree at `from` to `to` (made), returning the files copied.
fn copy_dir(from: &Path, to: &Path) -> std::io::Result<usize> {
    std::fs::create_dir_all(to)?;
    let mut files = 0;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            files += copy_dir(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), target)?;
            files += 1;
        }
    }
    Ok(files)
}

/// `YYYYMMDD-HHMMSSZ` for seconds since 1970 (UTC; days to civil date after H. Hinnant).
fn utc_stamp(secs: u64) -> String {
    let (days, rem) = ((secs / 86_400) as i64, secs % 86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}{month:02}{day:02}-{:02}{:02}{:02}Z",
        rem / 3600,
        rem / 60 % 60,
        rem % 60
    )
}

// Pending one-shot action bits.
const ACT_HEAL_ALL: u32 = 1 << 0;
const ACT_REPAIR_VEH: u32 = 1 << 1;
const ACT_CLEAR_WANTED: u32 = 1 << 2;
const ACT_RAISE_WANTED: u32 = 1 << 3;
const ACT_ADVANCE_TIME_2H: u32 = 1 << 4;
const ACT_SET_TIME_PRESET: u32 = 1 << 5;
const ACT_SET_CLOCK_SPEED: u32 = 1 << 6;
const ACT_SYNC_FREEZE_CLOCK: u32 = 1 << 7;
const ACT_NEXT_WEATHER: u32 = 1 << 8;
const ACT_SYNC_FREEZE_WEATHER: u32 = 1 << 9;
const ACT_RESET_WEATHER: u32 = 1 << 10;
const ACT_SPAWN_VEHICLE: u32 = 1 << 11;
const ACT_SYNC_GOD_MODE: u32 = 1 << 12;
const ACT_SET_GAME_SPEED: u32 = 1 << 13;
const ACT_SET_RAIN_LEVEL: u32 = 1 << 14;
const ACT_CYCLE_SEASON: u32 = 1 << 15;
const ACT_SYNC_NEVER_WANTED: u32 = 1 << 16;
const ACT_SYNC_VEH_GOD: u32 = 1 << 17;
const ACT_SYNC_UNLIMITED_AMMO: u32 = 1 << 18;
const ACT_SYNC_UNLOCK_ALL: u32 = 1 << 19;
const ACT_TP_WAYPOINT: u32 = 1 << 20;
const ACT_TP_FORWARD: u32 = 1 << 21;
const ACT_SAVE_POS: u32 = 1 << 22;
const ACT_TP_SAVED: u32 = 1 << 23;
const ACT_REFILL_AMMO: u32 = 1 << 24;
const ACT_SYNC_GIVE_WEAPONS: u32 = 1 << 25;
const ACT_SYNC_UNLOCK_CLOTHES: u32 = 1 << 26;
const ACT_CYCLE_HAIR: u32 = 1 << 27;
const ACT_CYCLE_BEARD: u32 = 1 << 28;
const ACT_CYCLE_WEARABLE: u32 = 1 << 29;
const ACT_RESET_ALL_MODS: u32 = 1 << 30;
const ACT_TP_STRIP_CLUB: u32 = 1 << 31;

/// One-shot live actions triggered from the F10 Mods tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    ResetAllMods,
    HealAll,
    RepairVehicle,
    ClearWanted,
    RaiseWanted,
    TeleportWaypoint,
    TeleportForward,
    SavePosition,
    TeleportSaved,
    TeleportStripClub,
    RefillAmmo,
    CycleHairStyle,
    CycleBeardStyle,
    CycleWearable,
    AdvanceTime2h,
    CycleTimePreset,
    CycleClockSpeed,
    CycleGameSpeed,
    NextWeather,
    CycleSeason,
    CycleRainLevel,
    ResetWeather,
    SpawnVehicle,
    CycleCrowdDensity,
    CycleTrafficDensity,
}

/// Persistent live toggles controlled from the F10 Mods tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Toggle {
    GodMode,
    NeverWanted,
    VehicleGodMode,
    UnlimitedAmmo,
    UnlockAllMode,
    GiveAllWeapons,
    UnlockAllClothes,
    NudeStrippers,
    FreezeClock,
    FreezeWeather,
}

#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    pub available: bool,
    pub trainer_available: bool,
    pub in_world: bool,
    pub wallet: i64,
    pub bank: i64,
    pub total: i64,
    pub wanted_stars: u32,
    pub in_vehicle: bool,
    pub clock_hour: i32,
    pub clock_minute: i32,
    pub clock_valid: bool,
    pub weather_idx: u32,
    pub weather_count: u32,
    pub weather_preset_idx: usize,
    pub weather_preset_active: bool,
    pub active_cycle_idx: u32,
    pub active_season_idx: u32,
    pub season_count: u32,
    pub god_mode: bool,
    pub never_wanted: bool,
    pub veh_god_mode: bool,
    pub unlimited_ammo: bool,
    pub unlock_all_mode: bool,
    pub give_all_weapons: bool,
    pub unlock_all_clothes: bool,
    pub nude_strippers: bool,
    pub freeze_clock: bool,
    pub freeze_weather: bool,
    pub active_mod_count: usize,
    pub cash_added_total: i64,
    pub saved_pos: Option<[f32; 3]>,
    pub strip_club_idx: usize,
    pub hair_idx: usize,
    pub hair_count: usize,
    pub beard_idx: usize,
    pub beard_count: usize,
    pub wearable_idx: usize,
    pub wearable_count: usize,
    pub clock_speed_idx: usize,
    pub game_speed_idx: usize,
    pub rain_preset_idx: usize,
    pub crowd_preset_idx: usize,
    pub traffic_preset_idx: usize,
    pub time_preset_idx: usize,
    pub vehicle_spawn_idx: usize,
    pub vehicle_spawn_count: usize,
    pub status: String,
    pub generation: u64,
}

static STATE: Mutex<Snapshot> = Mutex::new(Snapshot {
    available: false,
    trainer_available: false,
    in_world: false,
    wallet: 0,
    bank: 0,
    total: 0,
    wanted_stars: 0,
    in_vehicle: false,
    clock_hour: 0,
    clock_minute: 0,
    clock_valid: false,
    weather_idx: 0,
    weather_count: 0,
    weather_preset_idx: 0,
    weather_preset_active: false,
    active_cycle_idx: 0,
    active_season_idx: 0,
    season_count: 0,
    god_mode: false,
    never_wanted: false,
    veh_god_mode: false,
    unlimited_ammo: false,
    unlock_all_mode: false,
    give_all_weapons: false,
    unlock_all_clothes: false,
    nude_strippers: false,
    freeze_clock: false,
    freeze_weather: false,
    active_mod_count: 0,
    cash_added_total: 0,
    saved_pos: None,
    strip_club_idx: 0,
    hair_idx: 0,
    hair_count: 0,
    beard_idx: 0,
    beard_count: 0,
    wearable_idx: 0,
    wearable_count: 0,
    clock_speed_idx: 0,
    game_speed_idx: 0,
    rain_preset_idx: 0,
    crowd_preset_idx: 0,
    traffic_preset_idx: 0,
    time_preset_idx: 0,
    vehicle_spawn_idx: 0,
    vehicle_spawn_count: 0,
    status: String::new(),
    generation: 0,
});

unsafe fn verify_fn(base: usize, name: &str, f: &Function) -> Result<usize, String> {
    let addr = base + f.rva;
    // SAFETY: `base` is the mapped title image and `f.rva` is within `.text`.
    let found = unsafe { std::slice::from_raw_parts(addr as *const u8, f.entry.len()) };
    if found != f.entry {
        return Err(format!(
            "{name} at title+{:#x} mismatch: found {:02x?}, expected {:02x?}",
            f.rva, found, f.entry
        ));
    }
    Ok(addr)
}

/// Verifies every cash function's entry bytes in the mapped image at `base` and
/// arms the live cash helpers. Call once before the title runs.
///
/// # Safety
/// `base` must be the mapped title image matching `spec`'s build.
pub unsafe fn install(base: usize, spec: &Money) -> Result<(), String> {
    let inv_addr = unsafe { verify_fn(base, "get_local_inventory", &spec.get_local_inventory)? };
    let add_addr = unsafe { verify_fn(base, "add_item", &spec.add_item)? };
    let remove_addr = unsafe { verify_fn(base, "remove_item", &spec.remove_item)? };
    let wallet_addr = unsafe { verify_fn(base, "get_local_wallet_cash", &spec.get_local_wallet_cash)? };
    let bank_addr = unsafe { verify_fn(base, "get_local_bank_cash", &spec.get_local_bank_cash)? };
    let total_addr = unsafe { verify_fn(base, "get_local_total_cash", &spec.get_local_total_cash)? };

    // SAFETY: each address was signature-verified above and matches its ABI.
    let targets = unsafe {
        MoneyTargets {
            get_local_inventory: std::mem::transmute::<usize, GetLocalInventoryFn>(inv_addr),
            add_item: std::mem::transmute::<usize, AddItemFn>(add_addr),
            remove_item: std::mem::transmute::<usize, RemoveItemFn>(remove_addr),
            get_local_wallet_cash: std::mem::transmute::<usize, GetCashFn>(wallet_addr),
            get_local_bank_cash: std::mem::transmute::<usize, GetCashFn>(bank_addr),
            get_local_total_cash: std::mem::transmute::<usize, GetCashFn>(total_addr),
            invalid_txn_id_ptr: (base + spec.invalid_txn_id) as *const u32,
        }
    };

    let _ = MONEY_TARGETS.set(targets);
    if let Ok(mut guard) = STATE.lock() {
        guard.available = true;
        guard.status = "Ready. Pick a mod and press Enter/A.".to_owned();
    }
    Ok(())
}

/// Verifies every trainer function's entry bytes in the mapped image at `base`
/// and arms the live trainer/world helpers. Call once before the title runs.
///
/// # Safety
/// `base` must be the mapped title image matching `spec`'s build.
pub unsafe fn install_trainer(base: usize, spec: &Trainer) -> Result<(), String> {
    let is_ped_dead = unsafe { verify_fn(base, "is_ped_dead", &spec.is_ped_dead)? };
    let heal_ped = unsafe { verify_fn(base, "heal_ped", &spec.heal_ped)? };
    let refill_armor = unsafe { verify_fn(base, "refill_armor", &spec.refill_armor)? };
    let get_stamina_comp = unsafe { verify_fn(base, "get_stamina_comp", &spec.get_stamina_comp)? };
    let repair_vehicle = unsafe { verify_fn(base, "repair_vehicle", &spec.repair_vehicle)? };
    let get_veh_parts = unsafe { verify_fn(base, "get_veh_parts", &spec.get_veh_parts)? };
    let repair_veh_part = unsafe { verify_fn(base, "repair_veh_part", &spec.repair_veh_part)? };
    let get_wanted = unsafe { verify_fn(base, "get_wanted", &spec.get_wanted)? };
    let lower_wanted = unsafe { verify_fn(base, "lower_wanted", &spec.lower_wanted)? };
    let raise_wanted = unsafe { verify_fn(base, "raise_wanted", &spec.raise_wanted)? };
    let set_wanted = unsafe { verify_fn(base, "set_wanted", &spec.set_wanted)? };
    let set_weather_now_persist =
        unsafe { verify_fn(base, "set_weather_now_persist", &spec.set_weather_now_persist)? };
    let lookup_weather_by_hash =
        unsafe { verify_fn(base, "lookup_weather_by_hash", &spec.lookup_weather_by_hash)? };
    let set_weather_cycle_season_idx =
        unsafe { verify_fn(base, "set_weather_cycle_season_idx", &spec.set_weather_cycle_season_idx)? };
    let lookup_model = unsafe { verify_fn(base, "lookup_model", &spec.lookup_model)? };
    let request_model = unsafe { verify_fn(base, "request_model", &spec.request_model)? };
    let has_model_loaded = unsafe { verify_fn(base, "has_model_loaded", &spec.has_model_loaded)? };
    let release_model_req = unsafe { verify_fn(base, "release_model_req", &spec.release_model_req)? };
    let spawn_cheat_vehicle = unsafe { verify_fn(base, "spawn_cheat_vehicle", &spec.spawn_cheat_vehicle)? };
    let set_time_scale = unsafe { verify_fn(base, "set_time_scale", &spec.set_time_scale)? };
    let lock_mutex = unsafe { verify_fn(base, "lock_mutex", &spec.lock_mutex)? };
    let unlock_mutex = unsafe { verify_fn(base, "unlock_mutex", &spec.unlock_mutex)? };
    let clear_forced_weather = unsafe { verify_fn(base, "clear_forced_weather", &spec.clear_forced_weather)? };
    let add_seconds = unsafe { verify_fn(base, "add_seconds", &spec.add_seconds)? };
    let player_ped_handle = unsafe { verify_fn(base, "player_ped_handle", &spec.player_ped_handle)? };
    let entity_to_script_handle =
        unsafe { verify_fn(base, "entity_to_script_handle", &spec.entity_to_script_handle)? };
    let set_entity_invincible =
        unsafe { verify_fn(base, "set_entity_invincible", &spec.set_entity_invincible)? };
    let set_physical_invincible =
        unsafe { verify_fn(base, "set_physical_invincible", &spec.set_physical_invincible)? };
    let set_max_wanted_level =
        unsafe { verify_fn(base, "set_max_wanted_level", &spec.set_max_wanted_level)? };
    let clear_pursuit = unsafe { verify_fn(base, "clear_pursuit", &spec.clear_pursuit)? };
    let is_waypoint_active = unsafe { verify_fn(base, "is_waypoint_active", &spec.is_waypoint_active)? };
    let get_waypoint_coords =
        unsafe { verify_fn(base, "get_waypoint_coords", &spec.get_waypoint_coords)? };
    let get_entity_coords = unsafe { verify_fn(base, "get_entity_coords", &spec.get_entity_coords)? };
    let get_entity_forward_vector =
        unsafe { verify_fn(base, "get_entity_forward_vector", &spec.get_entity_forward_vector)? };
    let set_entity_coords = unsafe { verify_fn(base, "set_entity_coords", &spec.set_entity_coords)? };
    let request_collision_at_coord =
        unsafe { verify_fn(base, "request_collision_at_coord", &spec.request_collision_at_coord)? };
    let get_ground_z_and_normal =
        unsafe { verify_fn(base, "get_ground_z_and_normal", &spec.get_ground_z_and_normal)? };
    let freeze_entity_position =
        unsafe { verify_fn(base, "freeze_entity_position", &spec.freeze_entity_position)? };
    let set_ped_infinite_ammo_all =
        unsafe { verify_fn(base, "set_ped_infinite_ammo_all", &spec.set_ped_infinite_ammo_all)? };
    let set_ped_infinite_ammo_clip =
        unsafe { verify_fn(base, "set_ped_infinite_ammo_clip", &spec.set_ped_infinite_ammo_clip)? };
    let refill_current_weapon_ammo =
        unsafe { verify_fn(base, "refill_current_weapon_ammo", &spec.refill_current_weapon_ammo)? };
    let equip_inventory_item =
        unsafe { verify_fn(base, "equip_inventory_item", &spec.equip_inventory_item)? };
    let equip_inventory_item_mirror =
        unsafe { verify_fn(base, "equip_inventory_item_mirror", &spec.equip_inventory_item_mirror)? };
    let item_db_has_tag = unsafe { verify_fn(base, "item_db_has_tag", &spec.item_db_has_tag)? };
    let has_mirror_inv = unsafe { verify_fn(base, "has_mirror_inv", &spec.has_mirror_inv)? };
    let get_mirror_inv_id = unsafe { verify_fn(base, "get_mirror_inv_id", &spec.get_mirror_inv_id)? };
    let get_inventory_by_id = unsafe { verify_fn(base, "get_inventory_by_id", &spec.get_inventory_by_id)? };
    let lookup_apparel_db = unsafe { verify_fn(base, "lookup_apparel_db", &spec.lookup_apparel_db)? };
    let get_ped_info_comp = unsafe { verify_fn(base, "get_ped_info_comp", &spec.get_ped_info_comp)? };

    // SAFETY: each address was signature-verified above and matches its ABI.
    let targets = unsafe {
        TrainerTargets {
            local_player_ped_ptr: (base + spec.local_player_ped) as *const *mut c_void,
            local_player_vehicle_ptr: (base + spec.local_player_vehicle) as *const *mut c_void,
            spawn_blocked_flag_ptr: (base + spec.spawn_blocked_flag) as *const u8,
            weather_count_ptr: (base + spec.weather_count) as *const u32,
            weather_types_ptr: (base + spec.weather_types_ptr) as *const *const u8,
            weather_prev_type_ptr: (base + spec.weather_prev_type) as *const u32,
            weather_override_type_ptr: (base + spec.weather_override_type) as *mut u32,
            weather_release_dur_ptr: (base + spec.weather_release_dur) as *mut u32,
            weather_release_pending_ptr: (base + spec.weather_release_pending) as *mut u8,
            weather_hold_until_ptr: (base + spec.weather_hold_until) as *mut u32,
            weather_live_rain_ptr: (base + spec.weather_live_rain) as *const f32,
            rain_level_override_ptr: (base + spec.rain_level_override) as *mut f32,
            wetness_override_ptr: (base + spec.wetness_override) as *mut f32,
            weather_sets_ptr: (base + spec.weather_sets_ptr) as *const *const SetEntry,
            weather_set_count_ptr: (base + spec.weather_set_count) as *const u16,
            active_cycle_idx_ptr: (base + spec.active_cycle_idx) as *const u32,
            active_season_idx_ptr: (base + spec.active_season_idx) as *const u32,
            is_ped_dead: std::mem::transmute::<usize, IsPedDeadFn>(is_ped_dead),
            heal_ped: std::mem::transmute::<usize, PedVoidFn>(heal_ped),
            refill_armor: std::mem::transmute::<usize, PedVoidFn>(refill_armor),
            get_stamina_comp: std::mem::transmute::<usize, HandlePtrFn>(get_stamina_comp),
            repair_vehicle: std::mem::transmute::<usize, PedVoidFn>(repair_vehicle),
            get_veh_parts: std::mem::transmute::<usize, HandlePtrFn>(get_veh_parts),
            repair_veh_part: std::mem::transmute::<usize, PtrVoidFn>(repair_veh_part),
            get_wanted: std::mem::transmute::<usize, HandlePtrFn>(get_wanted),
            lower_wanted: std::mem::transmute::<usize, PedVoidFn>(lower_wanted),
            raise_wanted: std::mem::transmute::<usize, PedVoidFn>(raise_wanted),
            set_wanted: std::mem::transmute::<usize, SetWantedFn>(set_wanted),
            set_weather_now_persist: std::mem::transmute::<usize, SetWeatherNowFn>(set_weather_now_persist),
            lookup_weather_by_hash: std::mem::transmute::<usize, LookupWeatherByHashFn>(lookup_weather_by_hash),
            set_weather_cycle_season_idx: std::mem::transmute::<usize, SetWeatherSeasonIdxFn>(
                set_weather_cycle_season_idx,
            ),
            lookup_model: std::mem::transmute::<usize, LookupModelFn>(lookup_model),
            request_model: std::mem::transmute::<usize, RequestModelFn>(request_model),
            has_model_loaded: std::mem::transmute::<usize, HasModelLoadedFn>(has_model_loaded),
            release_model_req: std::mem::transmute::<usize, ReleaseModelReqFn>(release_model_req),
            spawn_cheat_vehicle: std::mem::transmute::<usize, SpawnVehicleFn>(spawn_cheat_vehicle),
            set_time_scale: std::mem::transmute::<usize, SetTimeScaleFn>(set_time_scale),
            lock_mutex: std::mem::transmute::<usize, MutexFn>(lock_mutex),
            unlock_mutex: std::mem::transmute::<usize, MutexFn>(unlock_mutex),
            clear_forced_weather: std::mem::transmute::<usize, ClearWeatherFn>(clear_forced_weather),
            add_seconds: std::mem::transmute::<usize, AddSecondsFn>(add_seconds),
            player_ped_handle: std::mem::transmute::<usize, PlayerPedHandleFn>(player_ped_handle),
            entity_to_script_handle: std::mem::transmute::<usize, EntityToHandleFn>(entity_to_script_handle),
            set_entity_invincible: std::mem::transmute::<usize, HandleBoolFn>(set_entity_invincible),
            set_physical_invincible: std::mem::transmute::<usize, PedU8Fn>(set_physical_invincible),
            set_max_wanted_level: std::mem::transmute::<usize, SetMaxWantedFn>(set_max_wanted_level),
            clear_pursuit: std::mem::transmute::<usize, PedU8Fn>(clear_pursuit),
            is_waypoint_active: std::mem::transmute::<usize, IsWaypointActiveFn>(is_waypoint_active),
            get_waypoint_coords: std::mem::transmute::<usize, GetWaypointCoordsFn>(get_waypoint_coords),
            get_entity_coords: std::mem::transmute::<usize, GetEntityCoordsFn>(get_entity_coords),
            get_entity_forward_vector: std::mem::transmute::<usize, GetEntityForwardFn>(
                get_entity_forward_vector,
            ),
            set_entity_coords: std::mem::transmute::<usize, SetEntityCoordsFn>(set_entity_coords),
            request_collision_at_coord: std::mem::transmute::<usize, RequestCollisionFn>(
                request_collision_at_coord,
            ),
            get_ground_z_and_normal: std::mem::transmute::<usize, GetGroundZFn>(get_ground_z_and_normal),
            freeze_entity_position: std::mem::transmute::<usize, HandleBoolFn>(freeze_entity_position),
            set_ped_infinite_ammo_all: std::mem::transmute::<usize, HandleBoolFn>(set_ped_infinite_ammo_all),
            set_ped_infinite_ammo_clip: std::mem::transmute::<usize, HandleBoolFn>(
                set_ped_infinite_ammo_clip,
            ),
            refill_current_weapon_ammo: std::mem::transmute::<usize, PedBoolFn>(refill_current_weapon_ammo),
            equip_inventory_item: std::mem::transmute::<usize, EquipInventoryItemFn>(equip_inventory_item),
            equip_inventory_item_mirror: std::mem::transmute::<usize, EquipInventoryItemMirrorFn>(
                equip_inventory_item_mirror,
            ),
            item_db_has_tag: std::mem::transmute::<usize, ItemDbKeyValidFn>(item_db_has_tag),
            has_mirror_inv: std::mem::transmute::<usize, U32ToU8Fn>(has_mirror_inv),
            get_mirror_inv_id: std::mem::transmute::<usize, U32ToU32Fn>(get_mirror_inv_id),
            get_inventory_by_id: std::mem::transmute::<usize, GetInvByIdFn>(get_inventory_by_id),
            lookup_apparel_db: std::mem::transmute::<usize, LookupApparelDbFn>(lookup_apparel_db),
            get_ped_info_comp: std::mem::transmute::<usize, HandlePtrFn>(get_ped_info_comp),
            inv_manager_ptr: (base + spec.inv_manager_ptr) as *const *mut c_void,
            model_hash_table_ptr: (base + spec.model_hash_table) as *const u8,
            unlock_manager_ptr: (base + spec.unlock_manager_ptr) as *const *mut u8,
            item_database_ptr: (base + spec.item_database_ptr) as *const *const u8,
            script_mutex_addr: base + spec.script_mutex,
            clock_ptr: (base + spec.clock) as *mut DateTime,
            clock_paused_ptr: (base + spec.clock_paused_flag) as *mut u8,
            clock_time_scale_ptr: (base + spec.clock_time_scale) as *mut f32,
            freeze_weather_ptr: (base + spec.freeze_weather) as *mut u8,
        }
    };

    let _ = TRAINER_TARGETS.set(targets);
    if let Ok(mut guard) = STATE.lock() {
        guard.trainer_available = true;
    }
    Ok(())
}

/// Returns whether the build's money helpers were verified and armed.
pub fn available() -> bool {
    MONEY_TARGETS.get().is_some()
}

/// Returns whether the build's trainer/world helpers were verified and armed.
pub fn trainer_available() -> bool {
    TRAINER_TARGETS.get().is_some()
}

/// True while the F10 Mods trainer intentionally holds a weather preset or Freeze Weather,
/// so `LARP_WEATHER_FIX`'s orphaned-lock watchdog does not clear the user's chosen weather.
pub fn trainer_weather_locked() -> bool {
    WEATHER_PRESET_ACTIVE.load(Ordering::Acquire) || FREEZE_WEATHER.load(Ordering::Acquire)
}

/// True after the user manually switched season via the F10 Mods trainer (cleared by Reset Weather),
/// so `LARP_WEATHER_FIX` does not snap the season back.
pub fn trainer_season_overridden() -> bool {
    SEASON_OVERRIDDEN.load(Ordering::Acquire)
}

/// Human-readable season name for the title's 4×2 seasonal weather table (verified DOY:
/// 1a=349 Dec, 1b=38 Feb, 2a=64 Mar, 2b=90 Mar, 3a=119 Apr, 3b=180 Jun, 4a=250 Sep, 4b=301 Oct).
pub fn season_label(cycle_idx: u32, season_idx: u32) -> &'static str {
    match (cycle_idx, season_idx) {
        (0, 0) => "Early Winter (1a)",
        (0, 1) => "Late Winter (1b)",
        (1, 0) => "Early Spring (2a)",
        (1, 1) => "Late Spring (2b)",
        (2, 0) => "Early Summer (3a)",
        (2, 1) => "Late Summer (3b)",
        (3, 0) => "Early Fall (4a)",
        (3, 1) => "Late Fall (4b)",
        _ => "Custom",
    }
}

/// Queues `amount` dollars to be added on the title's next main-thread frame.
pub fn queue_add(amount: i64) -> Result<(), &'static str> {
    if !available() {
        return Err("Money mod is not available for this game build.");
    }
    if amount <= 0 {
        return Err("Amount must be positive.");
    }
    let _ = PENDING_ADD.fetch_update(Ordering::AcqRel, Ordering::Acquire, |cur| {
        Some(cur.saturating_add(amount))
    });
    WORK_PENDING.store(true, Ordering::Release);
    Ok(())
}

/// Queues a one-shot trainer/world action to run on the next main-thread frame.
pub fn queue_action(action: Action) -> Result<String, &'static str> {
    // Population controls use Leonida 6's own live population hooks and work immediately.
    match action {
        Action::CycleCrowdDensity => {
            let next = (CROWD_PRESET_IDX.load(Ordering::Acquire) + 1) % DENSITY_PRESETS.len();
            CROWD_PRESET_IDX.store(next, Ordering::Release);
            let (label, scale) = DENSITY_PRESETS[next];
            crate::population::set_crowd(Some(scale));
            tracing::info!(scale, label, "trainer: set crowd density");
            return Ok(format!("Crowd density -> {label}"));
        }
        Action::CycleTrafficDensity => {
            let next = (TRAFFIC_PRESET_IDX.load(Ordering::Acquire) + 1) % DENSITY_PRESETS.len();
            TRAFFIC_PRESET_IDX.store(next, Ordering::Release);
            let (label, scale) = DENSITY_PRESETS[next];
            crate::population::set_traffic(Some(scale));
            tracing::info!(scale, label, "trainer: set traffic density");
            return Ok(format!("Traffic density -> {label}"));
        }
        _ => {}
    }

    if !trainer_available() {
        return Err("Trainer mods are not available for this game build.");
    }
    let (bit, msg) = match action {
        Action::ResetAllMods => {
            CROWD_PRESET_IDX.store(0, Ordering::Release);
            TRAFFIC_PRESET_IDX.store(0, Ordering::Release);
            crate::population::set_crowd(None);
            crate::population::set_traffic(None);
            GOD_MODE.store(false, Ordering::Release);
            NEVER_WANTED.store(false, Ordering::Release);
            VEH_GOD_MODE.store(false, Ordering::Release);
            UNLIMITED_AMMO.store(false, Ordering::Release);
            UNLOCK_ALL_MODE.store(false, Ordering::Release);
            GIVE_ALL_WEAPONS.store(false, Ordering::Release);
            UNLOCK_ALL_CLOTHES.store(false, Ordering::Release);
            crate::personal::set_nude_strippers(false);
            FREEZE_CLOCK.store(false, Ordering::Release);
            FREEZE_WEATHER.store(false, Ordering::Release);
            CLOCK_SPEED_IDX.store(0, Ordering::Release);
            GAME_SPEED_IDX.store(0, Ordering::Release);
            WEATHER_PRESET_ACTIVE.store(false, Ordering::Release);
            SEASON_OVERRIDDEN.store(false, Ordering::Release);
            RAIN_PRESET_IDX.store(0, Ordering::Release);
            (ACT_RESET_ALL_MODS, "Reverting all mods back to default pre-modded state...".to_owned())
        }
        Action::HealAll => (ACT_HEAL_ALL, "Refilling health, armor & stamina...".to_owned()),
        Action::RepairVehicle => (ACT_REPAIR_VEH, "Repairing current vehicle...".to_owned()),
        Action::ClearWanted => (ACT_CLEAR_WANTED, "Clearing wanted level...".to_owned()),
        Action::RaiseWanted => (ACT_RAISE_WANTED, "Adding +1 wanted star...".to_owned()),
        Action::TeleportWaypoint => (ACT_TP_WAYPOINT, "Teleporting to map waypoint...".to_owned()),
        Action::TeleportForward => (ACT_TP_FORWARD, "Teleporting +15m forward...".to_owned()),
        Action::SavePosition => (ACT_SAVE_POS, "Saving current position...".to_owned()),
        Action::TeleportSaved => (ACT_TP_SAVED, "Teleporting to saved position...".to_owned()),
        Action::TeleportStripClub => {
            let idx = STRIP_CLUB_IDX.load(Ordering::Acquire) % STRIP_CLUB_DESTS.len();
            let name = STRIP_CLUB_DESTS[idx].0;
            (ACT_TP_STRIP_CLUB, format!("Teleporting to {name}..."))
        }
        Action::RefillAmmo => (ACT_REFILL_AMMO, "Refilling ammo...".to_owned()),
        Action::CycleHairStyle => (ACT_CYCLE_HAIR, "Switching hairstyle...".to_owned()),
        Action::CycleBeardStyle => (ACT_CYCLE_BEARD, "Switching beard / facial hair...".to_owned()),
        Action::CycleWearable => (ACT_CYCLE_WEARABLE, "Equipping next wearable / outfit...".to_owned()),
        Action::AdvanceTime2h => (ACT_ADVANCE_TIME_2H, "Advancing game clock by +2 hours...".to_owned()),
        Action::CycleTimePreset => {
            let next = (TIME_PRESET_IDX.load(Ordering::Acquire) + 1) % TIME_PRESETS.len();
            TIME_PRESET_IDX.store(next, Ordering::Release);
            let label = TIME_PRESETS[next].0;
            (ACT_SET_TIME_PRESET, format!("Setting time of day to {label}..."))
        }
        Action::CycleClockSpeed => {
            let next = (CLOCK_SPEED_IDX.load(Ordering::Acquire) + 1) % CLOCK_SPEEDS.len();
            CLOCK_SPEED_IDX.store(next, Ordering::Release);
            let scale = CLOCK_SPEEDS[next];
            (ACT_SET_CLOCK_SPEED, format!("Setting clock speed to {}...", format_speed(scale)))
        }
        Action::CycleGameSpeed => {
            let next = (GAME_SPEED_IDX.load(Ordering::Acquire) + 1) % GAME_SPEEDS.len();
            GAME_SPEED_IDX.store(next, Ordering::Release);
            let label = GAME_SPEEDS[next].0;
            (ACT_SET_GAME_SPEED, format!("Setting game speed to {label}..."))
        }
        Action::NextWeather => {
            let next = if WEATHER_PRESET_ACTIVE.swap(true, Ordering::AcqRel) {
                (WEATHER_PRESET_IDX.load(Ordering::Acquire) + 1) % WEATHER_PRESETS.len()
            } else {
                0
            };
            WEATHER_PRESET_IDX.store(next, Ordering::Release);
            let label = WEATHER_PRESETS[next];
            (ACT_NEXT_WEATHER, format!("Setting weather to {label}..."))
        }
        Action::CycleSeason => {
            WEATHER_PRESET_ACTIVE.store(false, Ordering::Release);
            SEASON_OVERRIDDEN.store(true, Ordering::Release);
            FREEZE_WEATHER.store(false, Ordering::Release);
            RAIN_PRESET_IDX.store(0, Ordering::Release);
            (ACT_CYCLE_SEASON, "Switching to next season...".to_owned())
        }
        Action::CycleRainLevel => {
            let next = (RAIN_PRESET_IDX.load(Ordering::Acquire) + 1) % RAIN_PRESETS.len();
            RAIN_PRESET_IDX.store(next, Ordering::Release);
            let label = RAIN_PRESETS[next].0;
            (ACT_SET_RAIN_LEVEL, format!("Setting road wetness to {label}..."))
        }
        Action::ResetWeather => {
            WEATHER_PRESET_ACTIVE.store(false, Ordering::Release);
            SEASON_OVERRIDDEN.store(false, Ordering::Release);
            FREEZE_WEATHER.store(false, Ordering::Release);
            RAIN_PRESET_IDX.store(0, Ordering::Release);
            (ACT_RESET_WEATHER, "Resetting to dynamic weather...".to_owned())
        }
        Action::SpawnVehicle => {
            let total = SPAWNABLE_VEHICLES.get().map_or(CHEAT_VEHICLES.len(), Vec::len).max(1);
            let idx = VEHICLE_SPAWN_IDX.load(Ordering::Acquire) % total;
            (
                ACT_SPAWN_VEHICLE,
                format!("Streaming vehicle #{}/{total}...", idx + 1),
            )
        }
        Action::CycleCrowdDensity | Action::CycleTrafficDensity => unreachable!(),
    };
    PENDING_ACTIONS.fetch_or(bit, Ordering::AcqRel);
    WORK_PENDING.store(true, Ordering::Release);
    Ok(msg)
}

/// Flips a live trainer toggle and returns the new enabled state.
pub fn toggle(which: Toggle) -> Result<bool, &'static str> {
    if which == Toggle::NudeStrippers {
        if !crate::personal::available() {
            return Err("Outfit declothing engine is not available for this game build.");
        }
        let enabled = !crate::personal::nude_strippers_enabled();
        crate::personal::set_nude_strippers(enabled);
        let next_gen = GENERATION.fetch_add(1, Ordering::AcqRel).wrapping_add(1);
        if let Ok(mut st) = STATE.lock() {
            st.nude_strippers = enabled;
            st.generation = next_gen;
        }
        return Ok(enabled);
    }
    if !trainer_available() {
        return Err("Trainer mods are not available for this game build.");
    }
    let (flag, sync_bit) = match which {
        Toggle::GodMode => (&GOD_MODE, ACT_SYNC_GOD_MODE),
        Toggle::NeverWanted => (&NEVER_WANTED, ACT_SYNC_NEVER_WANTED),
        Toggle::VehicleGodMode => (&VEH_GOD_MODE, ACT_SYNC_VEH_GOD),
        Toggle::UnlimitedAmmo => (&UNLIMITED_AMMO, ACT_SYNC_UNLIMITED_AMMO),
        Toggle::UnlockAllMode => (&UNLOCK_ALL_MODE, ACT_SYNC_UNLOCK_ALL),
        Toggle::GiveAllWeapons => (&GIVE_ALL_WEAPONS, ACT_SYNC_GIVE_WEAPONS),
        Toggle::UnlockAllClothes => (&UNLOCK_ALL_CLOTHES, ACT_SYNC_UNLOCK_CLOTHES),
        Toggle::NudeStrippers => unreachable!(),
        Toggle::FreezeClock => (&FREEZE_CLOCK, ACT_SYNC_FREEZE_CLOCK),
        Toggle::FreezeWeather => (&FREEZE_WEATHER, ACT_SYNC_FREEZE_WEATHER),
    };
    let prev = flag.fetch_xor(true, Ordering::AcqRel);
    let enabled = !prev;
    if sync_bit != 0 {
        PENDING_ACTIONS.fetch_or(sync_bit, Ordering::AcqRel);
    }
    WORK_PENDING.store(true, Ordering::Release);
    Ok(enabled)
}

/// Requests a live balance/status refresh on the next main-thread frame.
pub fn request_refresh() {
    if available() || trainer_available() {
        WORK_PENDING.store(true, Ordering::Release);
    }
}

/// Returns the latest live snapshot for the F10 Mods tab.
pub fn snapshot() -> Snapshot {
    let mut snap = STATE.lock().map(|g| g.clone()).unwrap_or_default();
    snap.generation = GENERATION.load(Ordering::Acquire);
    snap.god_mode = GOD_MODE.load(Ordering::Acquire);
    snap.never_wanted = NEVER_WANTED.load(Ordering::Acquire);
    snap.veh_god_mode = VEH_GOD_MODE.load(Ordering::Acquire);
    snap.unlimited_ammo = UNLIMITED_AMMO.load(Ordering::Acquire);
    snap.unlock_all_mode = UNLOCK_ALL_MODE.load(Ordering::Acquire);
    snap.give_all_weapons = GIVE_ALL_WEAPONS.load(Ordering::Acquire);
    snap.unlock_all_clothes = UNLOCK_ALL_CLOTHES.load(Ordering::Acquire);
    snap.nude_strippers = crate::personal::nude_strippers_enabled();
    snap.freeze_clock = FREEZE_CLOCK.load(Ordering::Acquire);
    snap.freeze_weather = FREEZE_WEATHER.load(Ordering::Acquire);
    snap.cash_added_total = CASH_ADDED_TOTAL.load(Ordering::Acquire);
    snap.active_mod_count = usize::from(snap.god_mode)
        + usize::from(snap.never_wanted)
        + usize::from(snap.veh_god_mode)
        + usize::from(snap.unlimited_ammo)
        + usize::from(snap.unlock_all_mode)
        + usize::from(snap.give_all_weapons)
        + usize::from(snap.unlock_all_clothes)
        + usize::from(snap.nude_strippers)
        + usize::from(snap.freeze_clock)
        + usize::from(snap.freeze_weather)
        + usize::from(WEATHER_PRESET_ACTIVE.load(Ordering::Acquire))
        + usize::from(SEASON_OVERRIDDEN.load(Ordering::Acquire))
        + usize::from(CLOCK_SPEED_IDX.load(Ordering::Acquire) != 0)
        + usize::from(GAME_SPEED_IDX.load(Ordering::Acquire) != 0)
        + usize::from(RAIN_PRESET_IDX.load(Ordering::Acquire) != 0)
        + usize::from(CROWD_PRESET_IDX.load(Ordering::Acquire) != 0)
        + usize::from(TRAFFIC_PRESET_IDX.load(Ordering::Acquire) != 0)
        + usize::from(snap.cash_added_total > 0);
    snap.saved_pos = SAVED_POS.lock().ok().and_then(|g| *g);
    snap.strip_club_idx = STRIP_CLUB_IDX.load(Ordering::Acquire) % STRIP_CLUB_DESTS.len();
    snap.hair_idx = HAIR_STYLE_IDX.load(Ordering::Acquire);
    snap.beard_idx = BEARD_STYLE_IDX.load(Ordering::Acquire);
    snap.wearable_idx = WEARABLE_IDX.load(Ordering::Acquire);
    snap.clock_speed_idx = CLOCK_SPEED_IDX.load(Ordering::Acquire) % CLOCK_SPEEDS.len();
    snap.game_speed_idx = GAME_SPEED_IDX.load(Ordering::Acquire) % GAME_SPEEDS.len();
    snap.weather_preset_idx = WEATHER_PRESET_IDX.load(Ordering::Acquire) % WEATHER_PRESETS.len();
    snap.weather_preset_active = WEATHER_PRESET_ACTIVE.load(Ordering::Acquire);
    snap.rain_preset_idx = RAIN_PRESET_IDX.load(Ordering::Acquire) % RAIN_PRESETS.len();
    snap.crowd_preset_idx = CROWD_PRESET_IDX.load(Ordering::Acquire) % DENSITY_PRESETS.len();
    snap.traffic_preset_idx = TRAFFIC_PRESET_IDX.load(Ordering::Acquire) % DENSITY_PRESETS.len();
    snap.time_preset_idx = TIME_PRESET_IDX.load(Ordering::Acquire) % TIME_PRESETS.len();
    snap.vehicle_spawn_count = SPAWNABLE_VEHICLES.get().map_or(0, Vec::len);
    snap.vehicle_spawn_idx = if snap.vehicle_spawn_count > 0 {
        VEHICLE_SPAWN_IDX.load(Ordering::Acquire) % snap.vehicle_spawn_count
    } else {
        VEHICLE_SPAWN_IDX.load(Ordering::Acquire) % CHEAT_VEHICLES.len()
    };
    snap
}

/// Returns true and updates `last_gen` when the main thread has published a new snapshot.
pub fn changed(last_gen: &mut u64) -> bool {
    let cur = GENERATION.load(Ordering::Acquire);
    if cur != *last_gen {
        *last_gen = cur;
        true
    } else {
        false
    }
}

/// Formats an integer dollar amount with thousands separators (e.g. `$1,000,000`).
pub fn format_dollars(amount: i64) -> String {
    let neg = amount < 0;
    let digits = amount.unsigned_abs().to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3 + 2);
    if neg {
        out.push('-');
    }
    out.push('$');
    let len = digits.len();
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (len - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

/// Formats a clock multiplier compactly (e.g. `1x`, `0.25x`, `5x`, `20x`).
pub fn format_speed(scale: f32) -> String {
    if (scale.fract()).abs() < 1e-3 {
        format!("{}x", scale.round() as i32)
    } else {
        format!("{scale:.2}x")
    }
}

unsafe fn ped_handle(ped: *mut c_void) -> u32 {
    unsafe { (ped as *const u8).add(0x9C).cast::<u32>().read_unaligned() }
}

unsafe fn refill_stamina(t: &TrainerTargets, handle: u32) {
    let comp = unsafe { (t.get_stamina_comp)(handle) };
    if comp.is_null() {
        return;
    }
    // Exact stamina & breath reset sequence from `CHEAT2` (title+0x3011A27..0x3011A90).
    unsafe {
        if comp.add(0x1D8).read() == 0 && comp.add(0x348).read() == 0 {
            comp.add(0x154).cast::<u32>().write_unaligned(0);
        }
        if comp.add(0x290).read() == 0 && comp.add(0x349).read() == 0 {
            comp.add(0x20C).cast::<u32>().write_unaligned(0);
        }
        if comp.add(0x1D8).read() == 0 {
            comp.add(0x158).cast::<u32>().write_unaligned(0);
        }
    }
}

unsafe fn heal_player(t: &TrainerTargets, ped: *mut c_void, include_armor: bool) -> bool {
    let handle = unsafe { ped_handle(ped) };
    if unsafe { (t.is_ped_dead)(handle) } != 0 {
        return false;
    }
    unsafe {
        (t.heal_ped)(ped);
        if include_armor {
            (t.refill_armor)(ped);
        }
        refill_stamina(t, handle);
    }
    true
}

unsafe fn repair_vehicle_full(t: &TrainerTargets, veh: *mut c_void) {
    unsafe {
        (t.repair_vehicle)(veh);
        let handle = (veh as *const u8).add(0x9C).cast::<u32>().read_unaligned();
        let parts = (t.get_veh_parts)(handle);
        if !parts.is_null() {
            let count = parts.add(0xC4).cast::<u32>().read_unaligned();
            let arr = parts.add(0xC8).cast::<usize>().read_unaligned();
            if count > 0 && count <= 1024 && arr != 0 {
                for i in 0..(count as usize) {
                    (t.repair_veh_part)((arr + i * 0x14) as *mut u8);
                }
            }
        }
    }
}

unsafe fn read_wanted_stars(t: &TrainerTargets, ped: *mut c_void) -> u32 {
    if ped.is_null() {
        return 0;
    }
    let handle = unsafe { ped_handle(ped) };
    let wanted = unsafe { (t.get_wanted)(handle) };
    if wanted.is_null() {
        return 0;
    }
    let stars = unsafe { wanted.add(0x5F2C).cast::<u32>().read_unaligned() };
    stars.min(5)
}

unsafe fn clear_wanted_now(t: &TrainerTargets, ped: *mut c_void) {
    unsafe {
        (t.set_wanted)(ped, 0, 1, 1, 1);
        (t.clear_pursuit)(ped, 1);
        (t.lower_wanted)(ped);
    }
}

/// Returns the active local player ped's 16-byte script handle (caller must hold `script_mutex`).
unsafe fn get_player_script_handle_locked(t: &TrainerTargets) -> ScriptHandle {
    let mut handle = ScriptHandle::default();
    unsafe { (t.player_ped_handle)(&mut handle) };
    handle
}

/// Returns the script handle to move for teleportation: the current vehicle if driving/riding,
/// otherwise the local player ped. Caller must hold `script_mutex`.
unsafe fn get_teleport_target_handle_locked(t: &TrainerTargets, veh: *mut c_void) -> ScriptHandle {
    if !veh.is_null() {
        let mut vh = ScriptHandle::default();
        unsafe { (t.entity_to_script_handle)(veh, &mut vh, 2) };
        if vh.is_valid() {
            return vh;
        }
    }
    unsafe { get_player_script_handle_locked(t) }
}

/// Sets or clears real engine invincibility on the local player ped.
unsafe fn sync_player_invincible(t: &TrainerTargets, enabled: bool) {
    unsafe {
        (t.lock_mutex)(t.script_mutex_addr);
        let h = get_player_script_handle_locked(t);
        if h.is_valid() {
            (t.set_entity_invincible)(&h, u8::from(enabled));
        }
        (t.unlock_mutex)(t.script_mutex_addr);
    }
}

/// Sets or clears real engine invincibility on the player's current vehicle using validated
/// 16-byte script handles (`set_entity_invincible`) so despawned previous vehicles never UAF.
unsafe fn sync_vehicle_invincible(t: &TrainerTargets, veh: *mut c_void, enabled: bool) {
    let mut prev_guard = LAST_INVINCIBLE_VEH.lock().unwrap_or_else(|e| e.into_inner());
    let prev = *prev_guard;
    unsafe {
        (t.lock_mutex)(t.script_mutex_addr);
        let cur = if !veh.is_null() {
            let mut h = ScriptHandle::default();
            (t.entity_to_script_handle)(veh, &mut h, 2);
            h.is_valid().then_some(h)
        } else {
            None
        };
        if enabled {
            if let Some(cur_h) = cur {
                if let Some(prev_h) = prev {
                    if prev_h.0 != cur_h.0 {
                        (t.set_entity_invincible)(&prev_h, 0);
                    }
                }
                (t.set_entity_invincible)(&cur_h, 1);
                *prev_guard = Some(cur_h);
            }
        } else {
            if let Some(prev_h) = prev {
                (t.set_entity_invincible)(&prev_h, 0);
                *prev_guard = None;
            }
            if let Some(cur_h) = cur {
                if prev.is_none_or(|p| p.0 != cur_h.0) {
                    (t.set_entity_invincible)(&cur_h, 0);
                }
            }
        }
        (t.unlock_mutex)(t.script_mutex_addr);
    }
}

/// Sets or clears the engine's max wanted star cap (`0` for Never Wanted, `5` for normal).
unsafe fn sync_max_wanted(t: &TrainerTargets, never_wanted: bool) {
    let cap = if never_wanted { 0 } else { 5 };
    unsafe {
        (t.lock_mutex)(t.script_mutex_addr);
        (t.set_max_wanted_level)(cap);
        (t.unlock_mutex)(t.script_mutex_addr);
    }
}

/// Sets or clears infinite ammo + infinite clip (no reload) on the active player ped.
unsafe fn sync_unlimited_ammo(t: &TrainerTargets, ped: *mut c_void, enabled: bool) {
    unsafe {
        (t.lock_mutex)(t.script_mutex_addr);
        let h = get_player_script_handle_locked(t);
        if h.is_valid() {
            (t.set_ped_infinite_ammo_all)(&h, u8::from(enabled));
            (t.set_ped_infinite_ammo_clip)(&h, u8::from(enabled));
        }
        (t.unlock_mutex)(t.script_mutex_addr);
        if enabled && !ped.is_null() {
            let _ = (t.refill_current_weapon_ammo)(ped);
        }
    }
}

/// Begins a safe multi-frame ground-Z teleport to the active map waypoint.
unsafe fn start_waypoint_teleport(t: &TrainerTargets, veh: *mut c_void) -> String {
    let (active, wp) = unsafe {
        (t.lock_mutex)(t.script_mutex_addr);
        let active = (t.is_waypoint_active)() != 0;
        let mut wp = Vec4Aligned::default();
        if active {
            (t.get_waypoint_coords)(&mut wp);
        }
        (t.unlock_mutex)(t.script_mutex_addr);
        (active, wp)
    };
    if !active {
        return "Set a waypoint on the map first.".to_owned();
    }
    let [wx, wy, wz, _] = wp.0;
    if !wx.is_finite() || !wy.is_finite() || (wx.abs() < 0.01 && wy.abs() < 0.01) {
        return "Waypoint coordinates unavailable — try moving your map marker.".to_owned();
    }
    let fallback_z = if wz.is_finite() && wz > -100.0 && wz < 2000.0 {
        wz
    } else {
        30.0
    };
    unsafe {
        start_pending_teleport(t, veh, "waypoint", wx, wy, fallback_z, None);
    }
    format!("Teleporting to waypoint ({:.0}, {:.0}) — streaming ground...", wx, wy)
}

/// Starts a multi-frame collision-streaming teleport (moves current vehicle too if inside one).
unsafe fn start_pending_teleport(
    t: &TrainerTargets,
    veh: *mut c_void,
    label: &'static str,
    target_x: f32,
    target_y: f32,
    fallback_z: f32,
    exact_z: Option<f32>,
) {
    let initial_z = exact_z.unwrap_or(TELEPORT_PROBE_HEIGHTS[0]);
    let pos = Vec4Aligned([target_x, target_y, initial_z, 0.0]);
    unsafe {
        (t.lock_mutex)(t.script_mutex_addr);
        let h = get_teleport_target_handle_locked(t, veh);
        if h.is_valid() {
            (t.freeze_entity_position)(&h, 1);
            (t.request_collision_at_coord)(&pos);
            (t.set_entity_coords)(&h, &pos, 1, 0, 0, 1, 0.0);
        }
        (t.unlock_mutex)(t.script_mutex_addr);
    }
    if let Ok(mut guard) = PENDING_TELEPORT.lock() {
        *guard = Some(PendingTeleport {
            label,
            target_x,
            target_y,
            fallback_z,
            exact_z,
            probe_idx: 0,
            frames_at_probe: 0,
        });
        TELEPORT_ACTIVE.store(true, Ordering::Release);
    }
}

/// Polls an active multi-frame teleport, streaming collision and finding solid ground Z.
unsafe fn poll_teleport(t: &TrainerTargets, veh: *mut c_void) -> Option<String> {
    let Ok(mut guard) = PENDING_TELEPORT.lock() else {
        return None;
    };
    let Some(tp) = guard.as_mut() else {
        TELEPORT_ACTIVE.store(false, Ordering::Release);
        return None;
    };

    tp.frames_at_probe += 1;

    // Exact-Z teleport (saved position): give collision a few frames to stream, then unfreeze cleanly.
    if let Some(ez) = tp.exact_z {
        let pos = Vec4Aligned([tp.target_x, tp.target_y, ez, 0.0]);
        unsafe {
            (t.lock_mutex)(t.script_mutex_addr);
            let h = get_teleport_target_handle_locked(t, veh);
            if h.is_valid() {
                (t.request_collision_at_coord)(&pos);
                (t.set_entity_coords)(&h, &pos, 1, 0, 0, 1, 0.0);
                if tp.frames_at_probe >= 6 {
                    (t.freeze_entity_position)(&h, 0);
                }
            }
            (t.unlock_mutex)(t.script_mutex_addr);
        }
        if tp.frames_at_probe >= 6 {
            let done = guard.take().unwrap();
            TELEPORT_ACTIVE.store(false, Ordering::Release);
            tracing::info!(
                x = done.target_x,
                y = done.target_y,
                z = ez,
                "trainer: completed saved-position teleport"
            );
            return Some(format!(
                "Teleported to {} ({:.0}, {:.0}, {:.0})!",
                done.label, done.target_x, done.target_y, ez
            ));
        }
        return None;
    }

    // Ground-Z probe loop for waypoint teleports.
    let probe_z = TELEPORT_PROBE_HEIGHTS[tp.probe_idx.min(TELEPORT_PROBE_HEIGHTS.len() - 1)];
    let probe = Vec4Aligned([tp.target_x, tp.target_y, probe_z, 0.0]);
    let mut ground_z: f32 = 0.0;
    let mut normal = Vec4Aligned::default();

    let hit = unsafe {
        (t.lock_mutex)(t.script_mutex_addr);
        (t.request_collision_at_coord)(&probe);
        let hit = (t.get_ground_z_and_normal)(&probe, &mut ground_z, &mut normal) != 0;
        let h = get_teleport_target_handle_locked(t, veh);
        if hit && ground_z.is_finite() && ground_z > -200.0 && ground_z < 2000.0 {
            let land_z = ground_z + if veh.is_null() { 1.0 } else { 1.35 };
            let land = Vec4Aligned([tp.target_x, tp.target_y, land_z, 0.0]);
            if h.is_valid() {
                (t.set_entity_coords)(&h, &land, 1, 0, 0, 1, 0.0);
                (t.freeze_entity_position)(&h, 0);
            }
            (t.unlock_mutex)(t.script_mutex_addr);
            let done = guard.take().unwrap();
            TELEPORT_ACTIVE.store(false, Ordering::Release);
            tracing::info!(
                x = done.target_x,
                y = done.target_y,
                z = land_z,
                "trainer: teleported to waypoint ground"
            );
            return Some(format!(
                "Teleported to {} ({:.0}, {:.0}, {:.0})!",
                done.label, done.target_x, done.target_y, land_z
            ));
        }
        if tp.frames_at_probe >= TELEPORT_FRAMES_PER_PROBE {
            tp.frames_at_probe = 0;
            tp.probe_idx += 1;
            if tp.probe_idx < TELEPORT_PROBE_HEIGHTS.len() {
                let next_pos = Vec4Aligned([tp.target_x, tp.target_y, TELEPORT_PROBE_HEIGHTS[tp.probe_idx], 0.0]);
                if h.is_valid() {
                    (t.request_collision_at_coord)(&next_pos);
                    (t.set_entity_coords)(&h, &next_pos, 1, 0, 0, 1, 0.0);
                }
            }
        }
        (t.unlock_mutex)(t.script_mutex_addr);
        hit
    };

    if !hit && tp.probe_idx >= TELEPORT_PROBE_HEIGHTS.len() {
        let done = guard.take().unwrap();
        TELEPORT_ACTIVE.store(false, Ordering::Release);
        let safe_z = done.fallback_z.max(5.0) + 1.5;
        let land = Vec4Aligned([done.target_x, done.target_y, safe_z, 0.0]);
        unsafe {
            (t.lock_mutex)(t.script_mutex_addr);
            let h = get_teleport_target_handle_locked(t, veh);
            if h.is_valid() {
                (t.set_entity_coords)(&h, &land, 1, 0, 0, 1, 0.0);
                (t.freeze_entity_position)(&h, 0);
            }
            (t.unlock_mutex)(t.script_mutex_addr);
        }
        tracing::info!(
            x = done.target_x,
            y = done.target_y,
            z = safe_z,
            "trainer: waypoint teleport finished with fallback Z"
        );
        return Some(format!(
            "Teleported to {} ({:.0}, {:.0}, {:.0})!",
            done.label, done.target_x, done.target_y, safe_z
        ));
    }

    None
}

/// Teleports the player (or their current vehicle) +15m forward along their heading.
unsafe fn teleport_forward_now(t: &TrainerTargets, veh: *mut c_void) -> String {
    unsafe {
        (t.lock_mutex)(t.script_mutex_addr);
        let h = get_teleport_target_handle_locked(t, veh);
        if !h.is_valid() {
            (t.unlock_mutex)(t.script_mutex_addr);
            return "Player entity not ready for teleport.".to_owned();
        }
        let mut cur = Vec4Aligned::default();
        let mut fwd = Vec4Aligned::default();
        (t.get_entity_coords)(&mut cur, &h, 1);
        (t.get_entity_forward_vector)(&mut fwd, &h);
        let [cx, cy, cz, _] = cur.0;
        let [fx, fy, _, _] = fwd.0;
        if !(cx.is_finite() && cy.is_finite() && cz.is_finite() && fx.is_finite() && fy.is_finite()) {
            (t.unlock_mutex)(t.script_mutex_addr);
            return "Could not read current player coordinates.".to_owned();
        }
        let nx = cx + fx * 15.0;
        let ny = cy + fy * 15.0;
        let probe = Vec4Aligned([nx, ny, cz + 4.0, 0.0]);
        let mut gz: f32 = 0.0;
        let mut normal = Vec4Aligned::default();
        let hit = (t.get_ground_z_and_normal)(&probe, &mut gz, &mut normal) != 0;
        let nz = if hit && gz.is_finite() && (gz - cz).abs() <= 15.0 {
            gz + if veh.is_null() { 0.85 } else { 1.1 }
        } else {
            cz + 0.5
        };
        let dst = Vec4Aligned([nx, ny, nz, 0.0]);
        (t.request_collision_at_coord)(&dst);
        (t.set_entity_coords)(&h, &dst, 1, 0, 0, 1, 0.0);
        (t.unlock_mutex)(t.script_mutex_addr);
        tracing::info!(x = nx, y = ny, z = nz, "trainer: teleported forward +15m");
        format!("Teleported forward -> ({:.0}, {:.0}, {:.0})", nx, ny, nz)
    }
}

/// Saves the player's current world coordinates for instant return.
unsafe fn save_position_now(t: &TrainerTargets, veh: *mut c_void) -> String {
    let cur = unsafe {
        (t.lock_mutex)(t.script_mutex_addr);
        let h = get_teleport_target_handle_locked(t, veh);
        let mut pos = Vec4Aligned::default();
        let ok = h.is_valid();
        if ok {
            (t.get_entity_coords)(&mut pos, &h, 1);
        }
        (t.unlock_mutex)(t.script_mutex_addr);
        ok.then_some(pos.0)
    };
    let Some([x, y, z, _]) = cur else {
        return "Player entity not ready to save position.".to_owned();
    };
    if !(x.is_finite() && y.is_finite() && z.is_finite()) {
        return "Invalid player coordinates.".to_owned();
    }
    if let Ok(mut guard) = SAVED_POS.lock() {
        *guard = Some([x, y, z]);
    }
    tracing::info!(x, y, z, "trainer: saved teleport position");
    format!("Saved position ({:.0}, {:.0}, {:.0}).", x, y, z)
}

/// Unlocks and reveals every entry in `CUnlockManager` (`0xA922F90`), making all locked,
/// missable, and hidden weapons, clothes, outfits, and hairstyles unlocked and visible,
/// while ensuring negative restriction flags (like `UNLOCK_WARDROBE_RESTRICT` `0xFB48_8E67`)
/// are cleared instead of enabled.
/// Returns `(unlocked_now, total_entries)`.
unsafe fn sweep_unlock_manager(t: &TrainerTargets) -> (usize, usize) {
    let mgr = unsafe { t.unlock_manager_ptr.read_volatile() };
    if mgr.is_null() {
        return (0, 0);
    }
    let mutex_addr = (mgr as usize).wrapping_add(0x28);
    unsafe { (t.lock_mutex)(mutex_addr) };
    let cap = (unsafe { mgr.cast::<u32>().read_unaligned() } as usize).min(65_536);
    let slots = unsafe { mgr.add(0x08).cast::<*const UnlockSlot>().read_unaligned() };
    let mut added = UNLOCK_ADDED.lock().unwrap_or_else(|e| e.into_inner());
    let mut cleared = UNLOCK_CLEARED.lock().unwrap_or_else(|e| e.into_inner());
    let (counts, restrict_orig) = unsafe { sweep_slots(slots, cap, &mut added, &mut cleared) };
    drop(cleared);
    drop(added);
    unsafe { (t.unlock_mutex)(mutex_addr) };
    if let Some(orig) = restrict_orig {
        if !WARDROBE_RESTRICT_LOGGED.swap(true, Ordering::AcqRel) {
            tracing::info!(
                hash = format_args!("{UNLOCK_WARDROBE_RESTRICT:#010x}"),
                original_state = format_args!("{orig:#04x}"),
                "trainer: preserved/cleared wardrobe restriction unlock flag"
            );
        }
    }
    counts
}

/// Sets UNLOCKED (0x02) and VISIBLE (0x04) on every normal entry of `slots[..cap]`, adding to
/// `added` the bits each did not have. For negative restriction flags (`UNLOCK_WARDROBE_RESTRICT`
/// `0xFB48_8E67`), clears bit `0x02` instead so the Wardrobe shows the full `[inv + 0x90]`
/// container, recording any cleared bit in `cleared` for exact restore on revert.
/// Returns `((entries changed, entries), original state byte of UNLOCK_WARDROBE_RESTRICT)`.
unsafe fn sweep_slots(
    slots: *const UnlockSlot,
    cap: usize,
    added: &mut HashMap<u32, u8>,
    cleared: &mut HashMap<u32, u8>,
) -> ((usize, usize), Option<u8>) {
    let mut touched = 0usize;
    let mut total = 0usize;
    let mut restrict_orig = None;
    if slots.is_null() {
        return ((0, 0), None);
    }
    for i in 0..cap {
        let slot = unsafe { *slots.add(i) };
        if slot.hash == 0 || slot.state_ptr.is_null() {
            continue;
        }
        total += 1;
        let cur = unsafe { slot.state_ptr.read_volatile() };
        if slot.hash == UNLOCK_WARDROBE_RESTRICT {
            restrict_orig = Some(cur);
            let clear_bits = cur & 0x02;
            if clear_bits != 0 {
                unsafe { slot.state_ptr.write_volatile(cur & !clear_bits) };
                *cleared.entry(slot.hash).or_insert(0) |= clear_bits;
                touched += 1;
            }
            continue;
        }
        let new_bits = 0x06 & !cur;
        if new_bits != 0 {
            unsafe { slot.state_ptr.write_volatile(cur | new_bits) };
            *added.entry(slot.hash).or_insert(0) |= new_bits;
            touched += 1;
        }
    }
    ((touched, total), restrict_orig)
}

/// Reverts every bit change recorded in `added` (clears bits we set) and `cleared` (restores
/// bits we cleared on restriction flags like `UNLOCK_WARDROBE_RESTRICT`), and forgets them.
/// Returns the entries changed.
unsafe fn revert_slots(
    slots: *const UnlockSlot,
    cap: usize,
    added: &mut HashMap<u32, u8>,
    cleared: &mut HashMap<u32, u8>,
) -> usize {
    let mut reverted = 0usize;
    if !slots.is_null() {
        for i in 0..cap {
            let slot = unsafe { *slots.add(i) };
            if slot.state_ptr.is_null() {
                continue;
            }
            let cur = unsafe { slot.state_ptr.read_volatile() };
            let mut next = cur;
            if let Some(&bits) = added.get(&slot.hash) {
                next &= !bits;
            }
            if let Some(&bits) = cleared.get(&slot.hash) {
                next |= bits;
            }
            if next != cur {
                unsafe { slot.state_ptr.write_volatile(next) };
                reverted += 1;
            }
        }
    }
    added.clear();
    cleared.clear();
    reverted
}

/// The weather type showing now (`prev_type`, set by the title's own weather changes and by
/// `SetWeatherTypeNowPersist` alike), read before the clock moves.
unsafe fn current_weather(t: &TrainerTargets) -> Option<u32> {
    let count = unsafe { t.weather_count_ptr.read_volatile() };
    let cur = unsafe { t.weather_prev_type_ptr.read_volatile() };
    (count > 0 && cur < count).then_some(cur)
}

/// Puts `weather` back after the clock moved. A jump of the clock makes the title pick the
/// weather of the new hour from its day pattern (a Noon -> Midnight jump brought rain and
/// thunderstorms), so a time change holds the weather that was showing, through the title's
/// own `SetWeatherTypeNowPersist`, as a weather preset does. Reset Weather lets it change again.
unsafe fn restore_weather(t: &TrainerTargets, weather: Option<u32>) {
    let Some(idx) = weather else { return };
    unsafe {
        (t.lock_mutex)(t.script_mutex_addr);
        (t.set_weather_now_persist)(idx, 1);
        (t.unlock_mutex)(t.script_mutex_addr);
    }
}

/// Takes back every unlock, reveal, and restriction clear this run's sweeps made.
unsafe fn revert_unlock_manager(t: &TrainerTargets) -> usize {
    let mgr = unsafe { t.unlock_manager_ptr.read_volatile() };
    if mgr.is_null() {
        return 0;
    }
    // The title's lock first, then ours, as `sweep_unlock_manager` takes them.
    let mutex_addr = (mgr as usize).wrapping_add(0x28);
    unsafe { (t.lock_mutex)(mutex_addr) };
    let cap = (unsafe { mgr.cast::<u32>().read_unaligned() } as usize).min(65_536);
    let slots = unsafe { mgr.add(0x08).cast::<*const UnlockSlot>().read_unaligned() };
    let mut added = UNLOCK_ADDED.lock().unwrap_or_else(|e| e.into_inner());
    let mut cleared = UNLOCK_CLEARED.lock().unwrap_or_else(|e| e.into_inner());
    let reverted = unsafe { revert_slots(slots, cap, &mut added, &mut cleared) };
    drop(cleared);
    drop(added);
    unsafe { (t.unlock_mutex)(mutex_addr) };
    reverted
}

/// Checks if a `CItemDatabase` entry (`entry_ptr` at stride `0x68`) matches any of `wanted`
/// across all four engine-verified tag/category fields (from `0x3E9F5B0`, `0x55BDF90`, `0x55BDFE0`):
/// 1. `category_hash` at `entry + 0x14` (`info + 0x0C`)
/// 2. Primary `u32` tag array at `tag_set + 0x28` (count `u16` at `+0x30`)
/// 3. Secondary `[u32; 3]` tag/slot array at `tag_set + 0x18` (count `u16` at `+0x20`, first `u32`)
/// 4. Metadata `[u32; 2]` key/value pairs at `tag_set + 0x08` (count `u16` at `+0x10`)
unsafe fn item_db_entry_has_any_tag(entry: *const u8, wanted: &[u32]) -> bool {
    let category_hash = unsafe { entry.add(0x14).cast::<u32>().read_unaligned() };
    if category_hash != 0 && wanted.contains(&category_hash) {
        return true;
    }
    let tt = unsafe { entry.add(0x08).cast::<*const u8>().read_unaligned() };
    if tt.is_null() {
        return false;
    }
    // 1. Primary sorted `u32` tag array (`0x1450350` -> `0x55BDF90`).
    let tag1_count = usize::from(unsafe { tt.add(0x30).cast::<u16>().read_unaligned() }).min(256);
    let tag1_ptr = unsafe { tt.add(0x28).cast::<*const u32>().read_unaligned() };
    if tag1_count > 0 && !tag1_ptr.is_null() {
        for i in 0..tag1_count {
            let h = unsafe { tag1_ptr.add(i).read_unaligned() };
            if wanted.contains(&h) {
                return true;
            }
        }
    }
    // 2. Secondary sorted `[u32; 3]` tag/slot array (`0x333A330` -> `0x55BDFE0`; `0x0D55331`
    // reads `SLOT_HAIR` / `SLOT_BEARD` at element `[1]` `+0x04`). Check all 3 words.
    let tag2_count = usize::from(unsafe { tt.add(0x20).cast::<u16>().read_unaligned() }).min(256);
    let tag2_ptr = unsafe { tt.add(0x18).cast::<*const [u32; 3]>().read_unaligned() };
    if tag2_count > 0 && !tag2_ptr.is_null() {
        for i in 0..tag2_count {
            let [a, b, c] = unsafe { tag2_ptr.add(i).read_unaligned() };
            if wanted.contains(&a) || wanted.contains(&b) || wanted.contains(&c) {
                return true;
            }
        }
    }
    // 3. Metadata `[u32; 2]` key/value pairs (`0x3339EF2`).
    let pair_count = usize::from(unsafe { tt.add(0x10).cast::<u16>().read_unaligned() }).min(128);
    let pairs = unsafe { tt.add(0x08).cast::<*const [u32; 2]>().read_unaligned() };
    if pair_count > 0 && !pairs.is_null() {
        for i in 0..pair_count {
            let [k, v] = unsafe { pairs.add(i).read_unaligned() };
            if wanted.contains(&k) || wanted.contains(&v) {
                return true;
            }
        }
    }
    false
}

/// Checks whether a `CItemDatabase` entry's inline `CItemInfo` tag list (`info + 0x30/+0x38` =
/// `entry + 0x38/+0x40`, stride 8 bytes, verified at `0x2F7_FCEF..0x2F7_FD34` and `0x0B1_ED80`)
/// or its `tag_set` contains `tag`.
unsafe fn item_db_entry_info_tags_contain(entry: *const u8, tag: u32) -> bool {
    let info_tag_count = usize::from(unsafe { entry.add(0x40).cast::<u16>().read_unaligned() }).min(256);
    let info_tags = unsafe { entry.add(0x38).cast::<*const [u32; 2]>().read_unaligned() };
    if info_tag_count > 0 && !info_tags.is_null() {
        for i in 0..info_tag_count {
            let [t0, _] = unsafe { info_tags.add(i).read_unaligned() };
            if t0 == tag {
                return true;
            }
        }
    }
    unsafe { item_db_entry_has_any_tag(entry, &[tag]) }
}

/// Returns whether the local player ped is female (`[CPedInfo + 0x2B] & 0x08 != 0`, Lucia)
/// or male (`== 0`, Jason), verified at `0x277_282C..0x277_285C` and `0x2F7_FC7A..0x2F7_FC8D`.
unsafe fn is_local_ped_female(t: &TrainerTargets, ped: *mut c_void) -> Option<bool> {
    if ped.is_null() {
        return None;
    }
    let handle = unsafe { (ped as *const u8).add(0x9C).cast::<u32>().read_unaligned() };
    if handle == 0 {
        return None;
    }
    let ped_info = unsafe { (t.get_ped_info_comp)(handle) };
    if ped_info.is_null() {
        return None;
    }
    let flags = unsafe { ped_info.add(0x2B).read_unaligned() };
    Some((flags & 0x08) != 0)
}

/// Reads the live item count in `CInventory`'s `WARDROBE` bucket (`[inv + 0x70 + 8*4]` = `[inv + 0x90]`,
/// verified at `0x2EB_09EA`, `0x277_34B0`, `0x27C_6637`, `0x2F7_FC6C`).
unsafe fn read_wardrobe_bucket_count(inv: *mut c_void) -> Option<usize> {
    if inv.is_null() {
        return None;
    }
    let bucket = unsafe { (inv as *const u8).add(0x90).cast::<*const u8>().read_unaligned() };
    if bucket.is_null() {
        return None;
    }
    Some(usize::from(unsafe { bucket.add(0x10).cast::<u16>().read_unaligned() }))
}

/// Collects unowned wearable wardrobe clothing items from `CItemDatabase` that actually exist in
/// the title's Apparel DB (`0x006_5FB0` / `[0xAB5_66C0]`) and are not explicitly tagged only for
/// the opposite protagonist gender (`TAG_CLOTHING_FEMALE` / `TAG_CLOTHING_MALE`), skipping any
/// item already present in `inv`.
/// Returns `(items, is_female, total_db_wearables, skipped_filtered, skipped_owned)`.
unsafe fn collect_wardrobe_clothing_items(
    t: &TrainerTargets,
    ped: *mut c_void,
    inv: *mut c_void,
) -> (Vec<(u32, i64)>, Option<bool>, usize, usize, usize) {
    let owned: std::collections::HashSet<u32> = unsafe { collect_inventory_nodes(inv) }
        .into_iter()
        .map(|(_, hash, _, _)| hash)
        .collect();
    let is_female = unsafe { is_local_ped_female(t, ped) };
    let mut total_wearables = 0usize;
    let mut skipped_filtered = 0usize;
    let mut skipped_owned = 0usize;
    let items = unsafe {
        collect_item_db_items(t, |item_hash, item_type, entry| {
            // Do NOT bulk-add raw `ITEM_TYPE_COSMETIC` (`0xB9B4_0A57`) entries via `AddItem`:
            // dumping all 1,452 raw cosmetic entries bloated the autosave to 6,844 nodes and
            // crashed startup script `0x5b5eeffe` on reload (`0xC0000005` at `+0x3de39f1`).
            let is_wearable = item_type == ITEM_TYPE_CLOTHING
                || item_db_entry_has_any_tag(entry, &[SLOT_HAIR, SLOT_BEARD])
                || item_db_entry_has_any_tag(entry, &WEARABLE_SLOTS);
            if !is_wearable {
                return None;
            }
            total_wearables += 1;
            if item_type == ITEM_TYPE_CLOTHING {
                // `PopulateWardrobeCollection` (`0x277_357D`) and `AddToCollection` (`0x1D8_E164`)
                // skip any hash missing from Apparel DB `[0xAB5_66C0]`.
                if (t.lookup_apparel_db)(0, item_hash).is_null() {
                    skipped_filtered += 1;
                    return None;
                }
                if let Some(female) = is_female {
                    let has_f = item_db_entry_info_tags_contain(entry, TAG_CLOTHING_FEMALE);
                    let has_m = item_db_entry_info_tags_contain(entry, TAG_CLOTHING_MALE);
                    if (female && has_m && !has_f) || (!female && has_f && !has_m) {
                        skipped_filtered += 1;
                        return None;
                    }
                }
            }
            if owned.contains(&item_hash) {
                skipped_owned += 1;
                return None;
            }
            Some(1)
        })
    };
    (items, is_female, total_wearables, skipped_filtered, skipped_owned)
}

/// Scans `CItemDatabase` (`0xABB75A0`, `[+0x58]` stride `0x68`, `[+0x60]` u16 count) and
/// collects `(item_hash, quantity)` pairs matching `filter`.
unsafe fn collect_item_db_items<F>(t: &TrainerTargets, mut filter: F) -> Vec<(u32, i64)>
where
    F: FnMut(u32, u32, *const u8) -> Option<i64>,
{
    let db = unsafe { t.item_database_ptr.read_volatile() };
    if db.is_null() {
        return Vec::new();
    }
    let count = usize::from(unsafe { db.add(0x60).cast::<u16>().read_unaligned() }).min(32_768);
    let entries = unsafe { db.add(0x58).cast::<*const u8>().read_unaligned() };
    if count == 0 || entries.is_null() {
        return Vec::new();
    }
    let log_summary = !ITEM_DB_LOGGED.swap(true, Ordering::AcqRel);
    let mut type_counts: Vec<(u32, usize)> = Vec::new();
    let mut out = Vec::new();
    for i in 0..count {
        let entry = unsafe { entries.add(i * 0x68) };
        // `0x3339CA9`/`0x3339E7E`: `info = entry + 0x08`, `item_hash = *(info + 0x08)` (`entry + 0x10`).
        let mut item_hash = unsafe { entry.add(0x10).cast::<u32>().read_unaligned() };
        if item_hash == 0 {
            item_hash = unsafe { entry.cast::<u32>().read_unaligned() };
        }
        if item_hash == 0 || item_hash == CASH_ITEM_HASH {
            continue;
        }
        // `0x3E9F5C9` / `0x095C9F2`: `item_type = *(info + 0x10)` (`entry + 0x18`).
        let item_type = unsafe { entry.add(0x18).cast::<u32>().read_unaligned() };
        if log_summary {
            if let Some(slot) = type_counts.iter_mut().find(|(h, _)| *h == item_type) {
                slot.1 += 1;
            } else if type_counts.len() < 32 {
                type_counts.push((item_type, 1));
            }
        }
        if let Some(qty) = filter(item_hash, item_type, entry) {
            out.push((item_hash, qty));
        }
    }
    if log_summary {
        type_counts.sort_unstable_by(|a, b| b.1.cmp(&a.1));
        let top: Vec<String> = type_counts
            .iter()
            .take(10)
            .map(|(h, c)| format!("{h:#010x}:{c}"))
            .collect();
        tracing::info!(
            total_entries = count,
            top_item_types = %top.join(", "),
            "trainer: scanned CItemDatabase"
        );
    }
    out
}

/// Reads the 32-bit inventory ID from a live `CInventory*` via virtual slot 1 (`vtable[1](inv)`).
unsafe fn inventory_id(inv: *mut c_void) -> Option<u32> {
    if inv.is_null() {
        return None;
    }
    let vtable = unsafe { (inv as *const *const usize).read_unaligned() };
    if vtable.is_null() {
        return None;
    }
    let get_id_addr = unsafe { vtable.add(1).read_unaligned() };
    if get_id_addr == 0 {
        return None;
    }
    let get_id: unsafe extern "system" fn(*mut c_void) -> u32 = unsafe { std::mem::transmute(get_id_addr) };
    Some(unsafe { get_id(inv) })
}

/// Resolves the paired mirrored inventory (`(mirror_id, CInventory*)`, e.g., wardrobe/stash mirror)
/// for `inv`. `get_mirror_inv_id` (`0x1036C0`) is bidirectional: unlike `has_mirror_inv` (`0x13F4AB0`),
/// which only matches `0xC0000006..8`, `get_mirror_inv_id` also maps Story Mode player inventories
/// (`0xC0000002..4`) to their paired wardrobe mirror inventory (matching `0x2EC1060`).
unsafe fn resolve_mirror_inventory(t: &TrainerTargets, inv: *mut c_void) -> Option<(u32, *mut c_void)> {
    let inv_id = unsafe { inventory_id(inv)? };
    let mgr = unsafe { t.inv_manager_ptr.read_volatile() };
    if mgr.is_null() {
        return None;
    }
    let mirror_id = unsafe { (t.get_mirror_inv_id)(inv_id) };
    if mirror_id == 0 || mirror_id == u32::MAX || mirror_id == inv_id {
        return None;
    }
    let mirror_inv = unsafe { (t.get_inventory_by_id)(mgr, mirror_id) };
    (!mirror_inv.is_null() && mirror_inv != inv).then_some((mirror_id, mirror_inv))
}

/// Logs the active inventory ID, its mirror pairing, and all live inventories in the player/wardrobe
/// ID ranges (`0xC0000000..=0xC000000F`, `0xD0000000..=0xD000000F`) once per run.
unsafe fn log_live_inventories_once(t: &TrainerTargets, inv: *mut c_void) {
    if LIVE_INVS_LOGGED.swap(true, Ordering::AcqRel) {
        return;
    }
    let active_id = unsafe { inventory_id(inv) }.unwrap_or(0);
    let has_mirror_flag = unsafe { (t.has_mirror_inv)(active_id) } != 0;
    let mirror_id = unsafe { (t.get_mirror_inv_id)(active_id) };
    let mgr = unsafe { t.inv_manager_ptr.read_volatile() };
    let mut live: Vec<String> = Vec::new();
    if !mgr.is_null() {
        for base_id in [0xC000_0000u32, 0xD000_0000u32] {
            for off in 0..16u32 {
                let id = base_id | off;
                let ptr = unsafe { (t.get_inventory_by_id)(mgr, id) };
                if !ptr.is_null() {
                    let nodes = unsafe { collect_inventory_nodes(ptr) }.len();
                    let wardrobe = unsafe { read_wardrobe_bucket_count(ptr) }.unwrap_or(0);
                    let tag = if ptr == inv { "*" } else { "" };
                    live.push(format!("{id:#010x}{tag}:{nodes}(w={wardrobe})"));
                }
            }
        }
    }
    tracing::info!(
        active_inv_id = format_args!("{active_id:#010x}"),
        has_mirror_flag,
        mirror_id = format_args!("{mirror_id:#010x}"),
        live_inventories = %live.join(", "),
        "trainer: discovered live inventories"
    );
}

/// Enqueues a bulk item grant processed smoothly across frames via `CInventory::AddItem`.
fn start_bulk_grant(
    label: &'static str,
    kind: GrantKind,
    items: Vec<(u32, i64)>,
    equip_after: EquipAfterGrant,
) -> String {
    let total = items.len();
    if total == 0 {
        return format!("No {label} entries found in ItemDatabase yet.");
    }
    if let Ok(mut guard) = PENDING_GRANT.lock() {
        if let Some(existing) = guard.as_mut() {
            existing.items.extend(items);
            if equip_after != EquipAfterGrant::None {
                existing.equip_after = equip_after;
            }
        } else {
            *guard = Some(PendingItemGrant {
                label,
                kind,
                items,
                cursor: 0,
                accepted: 0,
                mirror_accepted: 0,
                equip_after,
                post_wait_frames: 0,
            });
        }
        GRANT_ACTIVE.store(true, Ordering::Release);
    }
    format!("Granting {total} {label} items (streaming safely)...")
}

/// Processes one paced batch of `PENDING_GRANT` on the main thread.
unsafe fn poll_bulk_grant(
    t: &TrainerTargets,
    m: &MoneyTargets,
    inv: *mut c_void,
    frame: u32,
) -> Option<String> {
    if inv.is_null() {
        return None;
    }
    let Ok(mut guard) = PENDING_GRANT.lock() else {
        return None;
    };
    let Some(grant) = guard.as_mut() else {
        GRANT_ACTIVE.store(false, Ordering::Release);
        return None;
    };

    // Wait for async inventory transactions to commit before logging final wardrobe count or auto-equipping.
    if grant.cursor >= grant.items.len() {
        if grant.post_wait_frames > 1 {
            grant.post_wait_frames -= 1;
            return None;
        }
        let done = guard.take().unwrap();
        GRANT_ACTIVE.store(false, Ordering::Release);
        let wardrobe_after = unsafe { read_wardrobe_bucket_count(inv) };
        let inv_nodes_after = unsafe { collect_inventory_nodes(inv) }.len();
        tracing::info!(
            label = done.label,
            total = done.items.len(),
            accepted = done.accepted,
            mirror_accepted = done.mirror_accepted,
            inv_nodes_after,
            wardrobe_bucket_after = ?wardrobe_after,
            "trainer: bulk grant committed"
        );
        return Some(match done.equip_after {
            EquipAfterGrant::None => format!(
                "Unlocked & granted {} ({}/{} added; wardrobe now has {} items)!",
                done.label,
                done.accepted,
                done.items.len(),
                wardrobe_after.unwrap_or(inv_nodes_after),
            ),
            EquipAfterGrant::Hair => unsafe { cycle_owned_category(t, m, inv, EquipAfterGrant::Hair, false) },
            EquipAfterGrant::Beard => unsafe { cycle_owned_category(t, m, inv, EquipAfterGrant::Beard, false) },
            EquipAfterGrant::Wearable => unsafe {
                cycle_owned_category(t, m, inv, EquipAfterGrant::Wearable, false)
            },
        });
    }

    if frame % BULK_STEP_FRAME_STRIDE != 0 {
        return None;
    }

    unsafe { log_live_inventories_once(t, inv) };
    let inv_id = unsafe { inventory_id(inv) }.unwrap_or(0);
    let mirror = unsafe { resolve_mirror_inventory(t, inv) };
    let invalid_id = unsafe { m.invalid_txn_id_ptr.read() };
    let flags: u8 = 0;
    let end = (grant.cursor + BULK_GRANT_PER_FRAME).min(grant.items.len());
    let mut newly_added: Vec<(u32, u32, i64)> = Vec::new();
    for &(item_hash, qty) in &grant.items[grant.cursor..end] {
        let mut txn_id = invalid_id;
        unsafe {
            (m.add_item)(inv, &mut txn_id, item_hash, qty, SILENT_ITEM_REASON, &flags);
        }
        if txn_id != invalid_id {
            grant.accepted += 1;
            newly_added.push((inv_id, item_hash, qty));
        }
        if let Some((mirror_id, minv)) = mirror {
            let mut mtxn_id = invalid_id;
            unsafe {
                (m.add_item)(minv, &mut mtxn_id, item_hash, qty, SILENT_ITEM_REASON, &flags);
            }
            if mtxn_id != invalid_id {
                grant.mirror_accepted += 1;
                newly_added.push((mirror_id, item_hash, qty));
            }
        }
    }
    if !newly_added.is_empty() {
        let tracker = match grant.kind {
            GrantKind::Clothes => &GRANTED_CLOTHES,
            GrantKind::Weapons => &GRANTED_WEAPONS,
        };
        if let Ok(mut list) = tracker.lock() {
            list.extend(newly_added);
        }
    }
    grant.cursor = end;

    if grant.cursor >= grant.items.len() {
        grant.post_wait_frames = ASYNC_REFRESH_FRAMES;
        return Some(format!(
            "Added {}/{} {} — committing to inventory...",
            grant.accepted,
            grant.items.len(),
            grant.label
        ));
    }

    if grant.cursor % (BULK_GRANT_PER_FRAME * 8) == 0 {
        return Some(format!(
            "Granting {}... {}/{} ({} added)",
            grant.label,
            grant.cursor,
            grant.items.len(),
            grant.accepted
        ));
    }
    None
}

/// Enqueues a batched removal of session-added items via `CInventory::RemoveItem` (`0x2EC_18F0`).
/// If a removal is already running, appends `items` so nothing is dropped.
fn start_bulk_remove(label: &'static str, items: Vec<(u32, u32, i64)>) -> String {
    let total = items.len();
    if total == 0 {
        return format!("No session-added {label} to remove.");
    }
    if let Ok(mut guard) = PENDING_REMOVE.lock() {
        if let Some(existing) = guard.as_mut() {
            existing.items.extend(items);
            existing.label = label;
            let combined = existing.items.len().saturating_sub(existing.cursor);
            REMOVE_ACTIVE.store(true, Ordering::Release);
            return format!("Removing {combined} {label} back to default state...");
        }
        *guard = Some(PendingItemRemove {
            label,
            items,
            cursor: 0,
            removed: 0,
        });
        REMOVE_ACTIVE.store(true, Ordering::Release);
    }
    format!("Removing {total} {label} back to default state...")
}

/// Processes one paced batch of `PENDING_REMOVE` on the main thread via `CInventory::RemoveItem`
/// using `SILENT_ITEM_REASON` so reverting mods never floods HUD databinding pools.
unsafe fn poll_bulk_remove(
    t: &TrainerTargets,
    m: &MoneyTargets,
    inv: *mut c_void,
    frame: u32,
) -> Option<String> {
    if inv.is_null() {
        return None;
    }
    if frame % BULK_STEP_FRAME_STRIDE != 0 {
        return None;
    }
    let Ok(mut guard) = PENDING_REMOVE.lock() else {
        return None;
    };
    let Some(rem) = guard.as_mut() else {
        REMOVE_ACTIVE.store(false, Ordering::Release);
        return None;
    };

    let cur_inv_id = unsafe { inventory_id(inv) };
    let mgr = unsafe { t.inv_manager_ptr.read_volatile() };
    let invalid_id = unsafe { m.invalid_txn_id_ptr.read() };
    let flags: u8 = 0;
    let end = (rem.cursor + BULK_REMOVE_PER_FRAME).min(rem.items.len());
    for &(target_inv_id, item_hash, qty) in &rem.items[rem.cursor..end] {
        let target_inv = if target_inv_id == 0 || Some(target_inv_id) == cur_inv_id {
            inv
        } else if !mgr.is_null() {
            unsafe { (t.get_inventory_by_id)(mgr, target_inv_id) }
        } else {
            std::ptr::null_mut()
        };
        if target_inv.is_null() {
            continue;
        }
        let mut txn_id = invalid_id;
        unsafe {
            (m.remove_item)(
                target_inv,
                &mut txn_id,
                item_hash,
                qty,
                DEFAULT_REMOVE_SLOT_HASH,
                SILENT_ITEM_REASON,
                &flags,
                0,
            );
        }
        if txn_id != invalid_id {
            rem.removed += 1;
        }
    }
    rem.cursor = end;

    if rem.cursor >= rem.items.len() {
        let done = guard.take().unwrap();
        REMOVE_ACTIVE.store(false, Ordering::Release);
        DELAYED_REFRESH_FRAMES.store(ASYNC_REFRESH_FRAMES, Ordering::Release);
        let wardrobe_after = unsafe { read_wardrobe_bucket_count(inv) };
        tracing::info!(
            label = done.label,
            total = done.items.len(),
            removed = done.removed,
            wardrobe_bucket_after = ?wardrobe_after,
            "trainer: bulk remove complete"
        );
        return Some(format!(
            "Reverted {} ({}/{} removed back to normal)!",
            done.label,
            done.removed,
            done.items.len(),
        ));
    }

    if rem.cursor % (BULK_REMOVE_PER_FRAME * 8) == 0 {
        return Some(format!(
            "Removing {}... {}/{} ({} removed)",
            rem.label,
            rem.cursor,
            rem.items.len(),
            rem.removed
        ));
    }
    None
}

/// Enumerates every live `CInventoryItem*` in the player's inventory container (`[inv + 0x10]`),
/// walking the container's SwissTable (`[+0x60]` bucket count, `[+0x68]` buckets of stride `0x190`,
/// verified in `0x54164A0`) with fallback to the `[+0x70]` root tree walk.
/// Returns `(node_ptr, item_hash, slot_hash, is_equipped)`.
unsafe fn collect_inventory_nodes(inv: *mut c_void) -> Vec<(*mut u8, u32, u32, bool)> {
    if inv.is_null() {
        return Vec::new();
    }
    let container = unsafe { (inv as *const u8).add(0x10).cast::<*const u8>().read_unaligned() };
    if container.is_null() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let push_node = |out: &mut Vec<(*mut u8, u32, u32, bool)>, node: *mut u8| {
        if node.is_null() {
            return;
        }
        let info = unsafe { node.add(0x38).cast::<*const u8>().read_unaligned() };
        let item_hash = if !info.is_null() {
            unsafe { info.add(0x08).cast::<u32>().read_unaligned() }
        } else {
            0
        };
        if item_hash == 0 || item_hash == CASH_ITEM_HASH {
            return;
        }
        let slot_hash = unsafe { node.add(0x40).cast::<u32>().read_unaligned() };
        // Verified in `0x3EABB33` -> `0x4DA4370`: bit 0 of `[node + 0x44]` is `is_equipped`.
        let is_equipped = (unsafe { node.add(0x44).read_unaligned() } & 1) != 0;
        out.push((node, item_hash, slot_hash, is_equipped));
    };

    // Primary path: walk the SwissTable at `[container + 0x60]` / `[container + 0x68]`.
    let bucket_count = (unsafe { container.add(0x60).cast::<u32>().read_unaligned() } as usize).min(4096);
    let buckets = unsafe { container.add(0x68).cast::<*const u8>().read_unaligned() };
    if bucket_count > 0 && !buckets.is_null() {
        for b in 0..bucket_count {
            let bucket = unsafe { buckets.add(b * 0x190) };
            for j in 0..16usize {
                let ctrl = unsafe { bucket.add(j).read_unaligned() };
                // Occupied SwissTable slot iff high bit is 0 (`0x54164F3` / `0x541656E`).
                if (ctrl & 0x80) == 0 {
                    let node = unsafe { bucket.add(0x20 + j * 0x18).cast::<*mut u8>().read_unaligned() };
                    push_node(&mut out, node);
                }
            }
        }
        if !out.is_empty() {
            return out;
        }
    }

    // Fallback: walk `[container + 0x70]` root tree with cycle/depth bounds.
    let root = unsafe { container.add(0x70).cast::<*mut u8>().read_unaligned() };
    if root.is_null() {
        return out;
    }
    let mut stack: Vec<(*mut u8, u8)> = vec![(root, 0)];
    let mut visited = 0usize;
    while let Some((node, depth)) = stack.pop() {
        if node.is_null() || depth > 16 || visited >= 8192 {
            continue;
        }
        visited += 1;
        push_node(&mut out, node);
        let child_count = usize::from(unsafe { node.add(0x10).cast::<u16>().read_unaligned() }).min(1024);
        let children = unsafe { node.add(0x08).cast::<*const *mut u8>().read_unaligned() };
        if child_count > 0 && !children.is_null() {
            for i in 0..child_count {
                let child = unsafe { *children.add(i) };
                if !child.is_null() {
                    stack.push((child, depth + 1));
                }
            }
        }
    }
    out
}

/// `CItemDatabase` entries by item hash, keyed as [`collect_item_db_items`] reads them (the
/// hash at `entry + 0x10`, else `+0x00`): the hashes the grants hand `AddItem`, so the ones an
/// owned item carries. (A binary search by `+0x00` alone found none of the 1951 owned items.)
unsafe fn item_db_index(t: &TrainerTargets) -> HashMap<u32, *const u8> {
    let db = unsafe { t.item_database_ptr.read_volatile() };
    let mut index = HashMap::new();
    if db.is_null() {
        return index;
    }
    let count = usize::from(unsafe { db.add(0x60).cast::<u16>().read_unaligned() }).min(32_768);
    let entries = unsafe { db.add(0x58).cast::<*const u8>().read_unaligned() };
    if entries.is_null() {
        return index;
    }
    index.reserve(count);
    for i in 0..count {
        let entry = unsafe { entries.add(i * 0x68) };
        for at in [0x10, 0x00] {
            let hash = unsafe { entry.add(at).cast::<u32>().read_unaligned() };
            if hash != 0 {
                index.entry(hash).or_insert(entry);
            }
        }
    }
    index
}

/// Whether a `CItemDatabase` entry is of the wearable/hair/beard category.
unsafe fn db_entry_matches_kind(entry: *const u8, kind: EquipAfterGrant) -> bool {
    let item_type = unsafe { entry.add(0x18).cast::<u32>().read_unaligned() };
    match kind {
        EquipAfterGrant::Hair => unsafe { item_db_entry_has_any_tag(entry, &[SLOT_HAIR, SLOT_PLCLTH_HAIR]) },
        EquipAfterGrant::Beard => unsafe { item_db_entry_has_any_tag(entry, &[SLOT_BEARD]) },
        EquipAfterGrant::Wearable => {
            item_type == ITEM_TYPE_CLOTHING
                || unsafe { item_db_entry_has_any_tag(entry, &WEARABLE_SLOTS) }
        }
        EquipAfterGrant::None => false,
    }
}

/// Cycles and live-equips the next owned Hair, Beard, or Wearable/Outfit item on the player
/// via `EquipItemAndMirror` (`0x2EE6830`, which calls `CInventory::EquipItem` on both primary
/// and mirrored inventories). If `auto_unlock_if_sparse` is true and fewer than 2 matching items
/// are owned, unlocks and grants matching items from `CItemDatabase` first.
unsafe fn cycle_owned_category(
    t: &TrainerTargets,
    m: &MoneyTargets,
    inv: *mut c_void,
    kind: EquipAfterGrant,
    auto_unlock_if_sparse: bool,
) -> String {
    if inv.is_null() {
        return "Player inventory not ready yet.".to_owned();
    }
    let nodes = unsafe { collect_inventory_nodes(inv) };
    let total_inv_nodes = nodes.len();
    let index = unsafe { item_db_index(t) };
    let in_db = |item_hash: u32| index.get(&item_hash).is_some_and(|&e| unsafe { db_entry_matches_kind(e, kind) });
    let matches: Vec<(*mut u8, u32, bool)> = nodes
        .iter()
        .copied()
        .filter(|&(_, item_hash, slot_hash, _)| match kind {
            EquipAfterGrant::Hair => slot_hash == SLOT_HAIR || slot_hash == SLOT_PLCLTH_HAIR || in_db(item_hash),
            EquipAfterGrant::Beard => slot_hash == SLOT_BEARD || in_db(item_hash),
            EquipAfterGrant::Wearable => WEARABLE_SLOTS.contains(&slot_hash) || in_db(item_hash),
            EquipAfterGrant::None => false,
        })
        .map(|(node, hash, _, is_equipped)| (node, hash, is_equipped))
        .collect();
    if matches.is_empty() {
        // What the owned items look like, for the next reading: hash, slot, and the database's type.
        let sample: Vec<String> = nodes
            .iter()
            .take(12)
            .map(|&(_, h, s, eq)| {
                let ty = index.get(&h).map(|&e| unsafe { e.add(0x18).cast::<u32>().read_unaligned() });
                format!("{h:#010x}/slot {s:#010x}/type {}/eq {eq}", ty.map_or("none".to_owned(), |t| format!("{t:#010x}")))
            })
            .collect();
        let known = nodes.iter().filter(|n| index.contains_key(&n.1)).count();
        let cosmetic_sample: Vec<String> = index
            .iter()
            .filter(|(_, e)| unsafe { e.add(0x18).cast::<u32>().read_unaligned() } == ITEM_TYPE_COSMETIC)
            .take(8)
            .map(|(&h, &e)| {
                let cat = unsafe { e.add(0x14).cast::<u32>().read_unaligned() };
                let tt = unsafe { e.add(0x08).cast::<*const u8>().read_unaligned() };
                let t2 = if !tt.is_null() {
                    let n = unsafe { tt.add(0x20).cast::<u16>().read_unaligned() };
                    let p = unsafe { tt.add(0x18).cast::<*const [u32; 3]>().read_unaligned() };
                    if n > 0 && !p.is_null() {
                        let [a, b, c] = unsafe { p.read_unaligned() };
                        format!("[{a:#010x},{b:#010x},{c:#010x}]")
                    } else {
                        "[]".to_owned()
                    }
                } else {
                    "null".to_owned()
                };
                format!("{h:#010x}/cat {cat:#010x}/t2 {t2}")
            })
            .collect();
        let mut cosmetic_cat_counts: HashMap<u32, usize> = HashMap::new();
        for (_, &e) in &index {
            if unsafe { e.add(0x18).cast::<u32>().read_unaligned() } == ITEM_TYPE_COSMETIC {
                let cat = unsafe { e.add(0x14).cast::<u32>().read_unaligned() };
                *cosmetic_cat_counts.entry(cat).or_insert(0) += 1;
            }
        }
        let mut cosmetic_cats_vec: Vec<(u32, usize)> = cosmetic_cat_counts.into_iter().collect();
        cosmetic_cats_vec.sort_unstable_by(|a, b| b.1.cmp(&a.1));
        let cosmetic_cats: Vec<String> = cosmetic_cats_vec
            .into_iter()
            .take(8)
            .map(|(cat, c)| format!("{cat:#010x}:{c}"))
            .collect();
        tracing::info!(
            total_inv_nodes,
            in_item_database = known,
            db_entries = index.len(),
            sample = %sample.join(", "),
            cosmetic_sample = %cosmetic_sample.join(", "),
            cosmetic_cats = %cosmetic_cats.join(", "),
            "trainer: owned items seen for a category with no match"
        );
    }

    if matches.len() < 2 && auto_unlock_if_sparse {
        back_up_saves_once();
        let _ = unsafe { sweep_unlock_manager(t) };
        UNLOCK_ALL_CLOTHES.store(true, Ordering::Release);
        let items = if kind == EquipAfterGrant::Wearable {
            let ped = unsafe { t.local_player_ped_ptr.read_volatile() };
            unsafe { collect_wardrobe_clothing_items(t, ped, inv) }.0
        } else {
            unsafe {
                collect_item_db_items(t, |_hash, _item_type, entry| match kind {
                    EquipAfterGrant::Hair => {
                        item_db_entry_has_any_tag(entry, &[SLOT_HAIR, SLOT_PLCLTH_HAIR]).then_some(1)
                    }
                    EquipAfterGrant::Beard => item_db_entry_has_any_tag(entry, &[SLOT_BEARD]).then_some(1),
                    EquipAfterGrant::Wearable | EquipAfterGrant::None => None,
                })
            }
        };
        if !items.is_empty() {
            let label = match kind {
                EquipAfterGrant::Hair => "hairstyles",
                EquipAfterGrant::Beard => "beards/facial hair",
                EquipAfterGrant::Wearable => "clothes & wearables",
                EquipAfterGrant::None => "items",
            };
            return start_bulk_grant(label, GrantKind::Clothes, items, kind);
        }
    }

    if matches.is_empty() {
        tracing::info!(total_inv_nodes, "trainer: no matching owned inventory items for category");
        return match kind {
            EquipAfterGrant::Hair => {
                "No hair items in inventory yet — run 'Unlock all clothes/hair' or visit a barber (all unlocked!)."
                    .to_owned()
            }
            EquipAfterGrant::Beard => {
                "No beard items in inventory yet — run 'Unlock all clothes/hair' or visit a barber (all unlocked!)."
                    .to_owned()
            }
            EquipAfterGrant::Wearable => {
                "No wearable items in inventory yet — run 'Unlock all clothes/hair' first.".to_owned()
            }
            EquipAfterGrant::None => String::new(),
        };
    }

    let (counter, name) = match kind {
        EquipAfterGrant::Hair => (&HAIR_STYLE_IDX, "Hair"),
        EquipAfterGrant::Beard => (&BEARD_STYLE_IDX, "Beard"),
        EquipAfterGrant::Wearable => (&WEARABLE_IDX, "Wearable"),
        EquipAfterGrant::None => return String::new(),
    };
    // Advance past the currently-equipped item so every click visibly changes the style.
    let mut idx = counter.fetch_add(1, Ordering::AcqRel) % matches.len();
    if matches.len() >= 2 && matches[idx].2 {
        idx = counter.fetch_add(1, Ordering::AcqRel) % matches.len();
    }
    let (node, item_hash, was_equipped) = matches[idx];
    let invalid_id = unsafe { m.invalid_txn_id_ptr.read() };
    let mut txn_id = invalid_id;
    unsafe {
        (t.equip_inventory_item_mirror)(&mut txn_id, inv, node, CASH_ADD_REASON);
    }
    if let Ok(mut g) = STATE.lock() {
        match kind {
            EquipAfterGrant::Hair => g.hair_count = matches.len(),
            EquipAfterGrant::Beard => g.beard_count = matches.len(),
            EquipAfterGrant::Wearable => g.wearable_count = matches.len(),
            EquipAfterGrant::None => {}
        }
    }
    tracing::info!(
        category = name,
        total_inv_nodes,
        slot = idx + 1,
        total = matches.len(),
        was_equipped,
        item_hash = format_args!("{item_hash:#010x}"),
        txn_id,
        "trainer: equipped live inventory item"
    );
    format!(
        "{name} -> #{}/{} ({item_hash:#010x})",
        idx + 1,
        matches.len()
    )
}

unsafe fn read_clock(t: &TrainerTargets) -> Option<(i32, i32)> {
    let dt = unsafe {
        (t.lock_mutex)(t.script_mutex_addr);
        let dt = t.clock_ptr.read_unaligned();
        (t.unlock_mutex)(t.script_mutex_addr);
        dt
    };
    if (0..=23).contains(&dt.hour) && (0..=59).contains(&dt.minute) {
        Some((dt.hour, dt.minute))
    } else {
        None
    }
}

/// Resolves the best representative index for each of our 8 `WEATHER_PRESETS`:
/// 0=Sunny, 1=Partly Cloudy, 2=Overcast, 3=Foggy, 4=Light Rain, 5=Heavy Rain,
/// 6=Thunderstorm, 7=Hurricane.
///
/// First queries `CWeather::LookupWeatherIndexByHash` (`0x1CD5210`, which also resolves
/// the engine's alias table) with canonical RAGE weather names, then falls back to the
/// verified `CWeatherType` floats (`+0x04` sun, `+0x14` precip, `+0x18` rain, `+0x1C` wind,
/// `+0x20` fog, `+0x30` sandstorm flag, `+0x38` mist) while avoiding duplicates.
unsafe fn discover_weather_presets(t: &TrainerTargets) -> &'static [Option<u32>; 8] {
    WEATHER_PRESET_MAP.get_or_init(|| {
        let count = unsafe { t.weather_count_ptr.read_volatile() } as usize;
        let arr = unsafe { t.weather_types_ptr.read_volatile() };
        if count == 0 || count > 512 || arr.is_null() {
            return [None; 8];
        }

        // Log the core weather table entries once for diagnostics.
        for i in 0..count.min(32) {
            let entry = unsafe { arr.add(i * 0x38) };
            let hash = unsafe { entry.cast::<u32>().read_unaligned() };
            let data = unsafe { entry.add(0x28).cast::<*const u8>().read_unaligned() };
            if data.is_null() {
                continue;
            }
            let sun = unsafe { data.add(0x04).cast::<f32>().read_unaligned() };
            let precip = unsafe { data.add(0x14).cast::<f32>().read_unaligned() };
            let rain = unsafe { data.add(0x18).cast::<f32>().read_unaligned() };
            let wind = unsafe { data.add(0x1C).cast::<f32>().read_unaligned() };
            let fog = unsafe { data.add(0x20).cast::<f32>().read_unaligned() };
            let sandstorm = unsafe { data.add(0x30).read_unaligned() };
            tracing::info!(
                idx = i,
                hash = format_args!("{hash:#010x}"),
                sun,
                precip,
                rain,
                wind,
                fog,
                sandstorm,
                "trainer: weather table entry"
            );
        }

        // Pass 1: the preset's own weather type, by its name hash in the table itself.
        let hashes: Vec<u32> = (0..count)
            .map(|i| unsafe { arr.add(i * 0x38).cast::<u32>().read_unaligned() })
            .collect();
        let mut out = presets_by_table_hash(&hashes);
        let mut used: Vec<u32> = out.iter().flatten().copied().collect();

        // Pass 2, for a preset whose names are not in the table: the engine's hash+alias resolver.
        for (slot_i, candidates) in WEATHER_PRESET_NAMES.iter().enumerate() {
            if out[slot_i].is_some() {
                continue;
            }
            for &name in *candidates {
                let idx = unsafe { (t.lookup_weather_by_hash)(joaat_lower(name)) };
                if (idx as usize) < count && !used.contains(&idx) {
                    out[slot_i] = Some(idx);
                    used.push(idx);
                    break;
                }
            }
        }

        // Pass 3: fallback classification using TRUE verified `CWeatherType` offsets (0x1D907CA).
        let mut best_sunny: Option<(u32, f32)> = None;
        let mut best_partly: Option<(u32, f32)> = None;
        let mut best_overcast: Option<(u32, f32)> = None;
        let mut best_fog: Option<(u32, f32)> = None;
        let mut best_light_rain: Option<(u32, f32)> = None;
        let mut best_heavy_rain: Option<(u32, f32)> = None;
        let mut best_thunder: Option<(u32, f32)> = None;
        let mut best_hurricane: Option<(u32, f32)> = None;

        for i in 0..count {
            let idx = i as u32;
            let entry = unsafe { arr.add(i * 0x38) };
            let data = unsafe { entry.add(0x28).cast::<*const u8>().read_unaligned() };
            if data.is_null() {
                continue;
            }
            let sun = unsafe { data.add(0x04).cast::<f32>().read_unaligned() };
            let precip = unsafe { data.add(0x14).cast::<f32>().read_unaligned() };
            let rain = unsafe { data.add(0x18).cast::<f32>().read_unaligned() };
            let wind = unsafe { data.add(0x1C).cast::<f32>().read_unaligned() };
            let fog = unsafe { data.add(0x20).cast::<f32>().read_unaligned() };
            let sandstorm = unsafe { data.add(0x30).read_unaligned() } != 0;
            let mist = unsafe { data.add(0x38).cast::<f32>().read_unaligned() };

            if !(sun.is_finite()
                && precip.is_finite()
                && rain.is_finite()
                && wind.is_finite()
                && fog.is_finite()
                && mist.is_finite())
            {
                continue;
            }
            // Never classify sandstorm as rain, overcast, or thunder.
            if sandstorm {
                continue;
            }

            let update_max = |slot: &mut Option<(u32, f32)>, score: f32| {
                if !used.contains(&idx) && slot.is_none_or(|(_, s)| score > s) {
                    *slot = Some((idx, score));
                }
            };

            if rain <= 0.02 {
                update_max(&mut best_sunny, sun * 2.0 - fog - mist - wind * 0.25);
                update_max(&mut best_partly, 1.0 - (sun - 0.5).abs() * 2.0 - fog);
                update_max(&mut best_overcast, (1.0 - sun) * 2.0 - fog * 1.5 - mist);
                if fog > 0.05 || mist > 0.05 {
                    update_max(&mut best_fog, fog * 2.0 + mist);
                }
            } else {
                if rain <= 0.60 {
                    update_max(&mut best_light_rain, 1.0 - (rain - 0.35).abs() * 2.0 - wind * 0.2);
                }
                update_max(&mut best_heavy_rain, rain * 2.0 + precip * 0.25 - wind * 0.2);
                update_max(&mut best_thunder, rain * 2.0 + (1.0 - sun) + wind * 0.5);
                update_max(&mut best_hurricane, wind * 2.0 + rain * 1.5 + precip * 0.25);
            }
        }

        let fallbacks = [
            best_sunny,
            best_partly,
            best_overcast,
            best_fog,
            best_light_rain.or(best_heavy_rain),
            best_heavy_rain.or(best_light_rain),
            best_thunder.or(best_heavy_rain),
            best_hurricane.or(best_thunder).or(best_heavy_rain),
        ];
        for (slot_i, fb) in fallbacks.into_iter().enumerate() {
            if out[slot_i].is_none() {
                if let Some((idx, _)) = fb {
                    out[slot_i] = Some(idx);
                }
            }
        }

        for (slot_i, opt_idx) in out.iter().enumerate() {
            if let Some(idx) = opt_idx {
                let entry = unsafe { arr.add((*idx as usize) * 0x38) };
                let hash = unsafe { entry.cast::<u32>().read_unaligned() };
                let data = unsafe { entry.add(0x28).cast::<*const u8>().read_unaligned() };
                if data.is_null() {
                    continue;
                }
                let sun = unsafe { data.add(0x04).cast::<f32>().read_unaligned() };
                let rain = unsafe { data.add(0x18).cast::<f32>().read_unaligned() };
                let wind = unsafe { data.add(0x1C).cast::<f32>().read_unaligned() };
                let fog = unsafe { data.add(0x20).cast::<f32>().read_unaligned() };
                let sandstorm = unsafe { data.add(0x30).read_unaligned() };
                let mist = unsafe { data.add(0x38).cast::<f32>().read_unaligned() };
                tracing::info!(
                    preset = WEATHER_PRESETS[slot_i],
                    idx,
                    hash = format_args!("{hash:#010x}"),
                    sun,
                    rain,
                    wind,
                    fog,
                    sandstorm,
                    mist,
                    "trainer: mapped weather preset"
                );
            }
        }
        out
    })
}

/// Counts all valid `(cycle_idx, season_idx)` slots in the title's loaded `weather_sets` table.
unsafe fn read_season_info(t: &TrainerTargets) -> (u32, u32, u32) {
    let set_count = usize::from(unsafe { t.weather_set_count_ptr.read_volatile() }).min(16);
    let sets = unsafe { t.weather_sets_ptr.read_volatile() };
    let cur_ci = unsafe { t.active_cycle_idx_ptr.read_volatile() };
    let cur_si = unsafe { t.active_season_idx_ptr.read_volatile() };
    if set_count == 0 || sets.is_null() {
        return (cur_ci, cur_si, 0);
    }
    let mut total = 0u32;
    for ci in 0..set_count {
        let set = unsafe { *sets.add(ci) };
        if !set.cycles.is_null() {
            total += u32::from(set.count.min(8));
        }
    }
    (cur_ci, cur_si, total)
}

/// Cycles to the next `(cycle_idx, season_idx)` in the game's seasonal weather table.
unsafe fn cycle_season_now(t: &TrainerTargets) -> String {
    let set_count = usize::from(unsafe { t.weather_set_count_ptr.read_volatile() }).min(16);
    let sets = unsafe { t.weather_sets_ptr.read_volatile() };
    if set_count == 0 || sets.is_null() {
        return "Season table not initialized yet.".to_owned();
    }
    let mut slots: Vec<(u32, u32, i32)> = Vec::new();
    for ci in 0..set_count {
        let set = unsafe { *sets.add(ci) };
        if set.cycles.is_null() {
            continue;
        }
        let sub_count = usize::from(set.count).min(8);
        for si in 0..sub_count {
            let cyc = unsafe { *set.cycles.add(si) };
            slots.push((ci as u32, si as u32, cyc.day_of_year));
        }
    }
    if slots.is_empty() {
        return "No seasons found in weather table.".to_owned();
    }
    let cur_ci = unsafe { t.active_cycle_idx_ptr.read_volatile() };
    let cur_si = unsafe { t.active_season_idx_ptr.read_volatile() };
    if let Ok(mut orig) = ORIG_SEASON.lock() {
        if orig.is_none() {
            *orig = Some((cur_ci, cur_si));
        }
    }
    let cur_pos = slots
        .iter()
        .position(|&(ci, si, _)| ci == cur_ci && si == cur_si)
        .unwrap_or(0);
    let next_pos = (cur_pos + 1) % slots.len();
    let (dst_ci, dst_si, doy) = slots[next_pos];

    unsafe {
        (t.lock_mutex)(t.script_mutex_addr);
        t.freeze_weather_ptr.write_volatile(0);
        t.weather_release_dur_ptr.write_volatile(0);
        t.weather_release_pending_ptr.write_volatile(0);
        t.weather_hold_until_ptr.write_volatile(0);
        t.weather_override_type_ptr.write_volatile(u32::MAX);
        t.rain_level_override_ptr.write_volatile(-1.0);
        t.wetness_override_ptr.write_volatile(-1.0);
        (t.clear_forced_weather)();
        (t.set_weather_cycle_season_idx)(dst_ci, dst_si);
        (t.unlock_mutex)(t.script_mutex_addr);
    }
    WEATHER_PRESET_ACTIVE.store(false, Ordering::Release);
    SEASON_OVERRIDDEN.store(true, Ordering::Release);
    FREEZE_WEATHER.store(false, Ordering::Release);
    RAIN_PRESET_IDX.store(0, Ordering::Release);
    let label = season_label(dst_ci, dst_si);
    tracing::info!(
        from_cycle = cur_ci,
        from_sub = cur_si,
        to_cycle = dst_ci,
        to_sub = dst_si,
        day_of_year = doy,
        label,
        "trainer: switched weather season"
    );
    format!(
        "Season -> {label} ({}/{}, DOY {doy})",
        next_pos + 1,
        slots.len()
    )
}

/// Discovers all valid, unblocked `CVehicleModelInfo` 64-bit model hashes from the title's live
/// model hash table (`0x76D_5CD0`, verified in `lookup_model` `0xBF810`). Uses the known-working
/// cheat vehicle hash (`0x10D3_23D5_55AC_74DB`) to read the exact `CVehicleModelInfo` C++ vtable,
/// then collects every non-blocklisted model sharing that vtable (placing newly discovered cars/
/// vehicles ahead of the fallback bike so cycling immediately spawns varied vehicles).
unsafe fn discover_spawnable_vehicles(t: &TrainerTargets) -> &'static [u64] {
    SPAWNABLE_VEHICLES.get_or_init(|| {
        const KNOWN_BIKE: u64 = 0x10D3_23D5_55AC_74DB;
        let mut known_midx: u32 = 0x3F_FFFF;
        let known_info = unsafe { (t.lookup_model)(KNOWN_BIKE, &mut known_midx, 0) };
        let veh_vtable = if !known_info.is_null() && (!known_midx & 0x3F_FFFF) != 0 {
            unsafe { (known_info as *const usize).read_unaligned() }
        } else {
            0
        };

        let mut vehicles: Vec<u64> = Vec::new();
        if veh_vtable != 0 && !t.model_hash_table_ptr.is_null() {
            let num_buckets = (unsafe { t.model_hash_table_ptr.add(0x04).cast::<u32>().read_unaligned() } as usize)
                .min(65_536);
            let mut seen: std::collections::HashSet<u64> = std::collections::HashSet::new();
            for b in 0..num_buckets {
                let bucket = unsafe { t.model_hash_table_ptr.add(b * 0x58) };
                let count = (unsafe { bucket.add(0x0C).cast::<u32>().read_unaligned() } as usize).min(65_536);
                let hashes = unsafe { bucket.add(0x10).cast::<*const u64>().read_unaligned() };
                if count == 0 || hashes.is_null() {
                    continue;
                }
                for i in 0..count {
                    let h = unsafe { hashes.add(i).read_unaligned() };
                    if h == 0 || h == KNOWN_BIKE || !seen.insert(h) {
                        continue;
                    }
                    let mut midx: u32 = 0x3F_FFFF;
                    let info = unsafe { (t.lookup_model)(h, &mut midx, 0) };
                    if !info.is_null() && (!midx & 0x3F_FFFF) != 0 {
                        let vt = unsafe { (info as *const usize).read_unaligned() };
                        if vt == veh_vtable {
                            vehicles.push(h);
                        }
                    }
                }
            }
            if !known_info.is_null() && (!known_midx & 0x3F_FFFF) != 0 {
                vehicles.push(KNOWN_BIKE);
            }
        }
        if vehicles.is_empty() {
            for &h in &CHEAT_VEHICLES {
                let mut midx: u32 = 0x3F_FFFF;
                let info = unsafe { (t.lookup_model)(h, &mut midx, 0) };
                if !info.is_null() && (!midx & 0x3F_FFFF) != 0 {
                    vehicles.push(h);
                }
            }
        }
        tracing::info!(
            count = vehicles.len(),
            veh_vtable = format_args!("{veh_vtable:#x}"),
            "trainer: discovered live spawnable vehicle models"
        );
        vehicles
    })
}

/// Begins an asynchronous model streaming request for the next valid vehicle model
/// hash, so `spawn_cheat_vehicle` (`0x3011D30`) sees `HasModelLoaded == 1` and spawns it.
unsafe fn start_vehicle_spawn(t: &TrainerTargets, veh: *mut c_void) -> String {
    let blocked = unsafe { t.spawn_blocked_flag_ptr.read_volatile() } != 0;
    let bad_veh = !veh.is_null() && {
        let kind = unsafe { (veh as *const u8).add(0xFA).read_unaligned() };
        kind.wrapping_add(0xF4) < 3
    };
    if blocked || bad_veh {
        return "Cannot spawn vehicle right now (interior/cutscene/aircraft).".to_owned();
    }

    let vehicles = unsafe { discover_spawnable_vehicles(t) };
    if vehicles.is_empty() {
        return "No valid vehicle models found in model table.".to_owned();
    }

    // Release any previous in-flight streaming request cleanly before starting a new one.
    if let Ok(mut slot_guard) = PENDING_SPAWN.lock() {
        if let Some(mut old) = slot_guard.take() {
            unsafe { (t.release_model_req)(old.req.as_mut_ptr()) };
        }
        SPAWN_ACTIVE.store(false, Ordering::Release);

        let total = vehicles.len();
        for _ in 0..total.min(16) {
            let idx = VEHICLE_SPAWN_IDX.fetch_add(1, Ordering::AcqRel) % total;
            let hash = vehicles[idx];
            let mut model_idx: u32 = 0x3F_FFFF;
            let info = unsafe { (t.lookup_model)(hash, &mut model_idx, 0) };
            if info.is_null() || (!model_idx & 0x3F_FFFF) == 0 {
                continue;
            }
            let mut req = [0u16; 4];
            unsafe { (t.request_model)(req.as_mut_ptr(), model_idx) };
            let already_loaded = unsafe { (t.has_model_loaded)(req.as_mut_ptr()) } != 0;
            if already_loaded {
                unsafe { (t.spawn_cheat_vehicle)(hash) };
                tracing::info!(
                    slot = idx + 1,
                    total,
                    model_idx,
                    hash = format_args!("{hash:#018x}"),
                    "trainer: spawned vehicle immediately (already resident)"
                );
                *slot_guard = Some(PendingVehicleSpawn {
                    req,
                    hash,
                    slot: idx + 1,
                    total,
                    model_idx,
                    phase: SpawnPhase::PostSpawnHold,
                    frames_waited: 0,
                    frames_left: VEHICLE_POST_SPAWN_HOLD_FRAMES,
                });
                SPAWN_ACTIVE.store(true, Ordering::Release);
                return format!("Spawned vehicle #{}/{total}!", idx + 1);
            }

            tracing::info!(
                slot = idx + 1,
                total,
                model_idx,
                hash = format_args!("{hash:#018x}"),
                "trainer: requested vehicle model for async streaming"
            );
            *slot_guard = Some(PendingVehicleSpawn {
                req,
                hash,
                slot: idx + 1,
                total,
                model_idx,
                phase: SpawnPhase::Streaming,
                frames_waited: 0,
                frames_left: VEHICLE_STREAM_TIMEOUT_FRAMES,
            });
            SPAWN_ACTIVE.store(true, Ordering::Release);
            return format!(
                "Loading vehicle #{}/{total} (spawns automatically when ready)...",
                idx + 1,
            );
        }
    }
    "No valid vehicle models found in model table.".to_owned()
}

/// Advances any in-flight cheat vehicle model streaming request on the main thread.
/// Returns `Some(status_message)` when a spawn completes or times out.
unsafe fn poll_vehicle_spawn(t: &TrainerTargets) -> Option<String> {
    let Ok(mut guard) = PENDING_SPAWN.lock() else {
        return None;
    };
    let Some(pending) = guard.as_mut() else {
        SPAWN_ACTIVE.store(false, Ordering::Release);
        return None;
    };

    match pending.phase {
        SpawnPhase::Streaming => {
            pending.frames_waited += 1;
            if unsafe { (t.has_model_loaded)(pending.req.as_mut_ptr()) } != 0 {
                let hash = pending.hash;
                let slot = pending.slot;
                let total = pending.total;
                let model_idx = pending.model_idx;
                let waited = pending.frames_waited;
                unsafe { (t.spawn_cheat_vehicle)(hash) };
                tracing::info!(
                    slot,
                    total,
                    model_idx,
                    waited_frames = waited,
                    hash = format_args!("{hash:#018x}"),
                    "trainer: vehicle model loaded & spawned"
                );
                pending.phase = SpawnPhase::PostSpawnHold;
                pending.frames_left = VEHICLE_POST_SPAWN_HOLD_FRAMES;
                return Some(format!("Spawned vehicle #{slot}/{total}!"));
            }
            if pending.frames_left <= 1 {
                let mut expired = guard.take().unwrap();
                unsafe { (t.release_model_req)(expired.req.as_mut_ptr()) };
                SPAWN_ACTIVE.store(false, Ordering::Release);
                tracing::warn!(
                    slot = expired.slot,
                    model_idx = expired.model_idx,
                    "trainer: cheat vehicle streaming timed out"
                );
                return Some(format!(
                    "Cheat vehicle #{} timed out streaming; try pressing again.",
                    expired.slot
                ));
            }
            pending.frames_left -= 1;
            None
        }
        SpawnPhase::PostSpawnHold => {
            if pending.frames_left <= 1 {
                let mut done = guard.take().unwrap();
                unsafe { (t.release_model_req)(done.req.as_mut_ptr()) };
                SPAWN_ACTIVE.store(false, Ordering::Release);
            } else {
                pending.frames_left -= 1;
            }
            None
        }
    }
}

/// Runs active per-frame trainer toggles and drains queued cash/mod actions on
/// the title's main update thread.
///
/// # Safety
/// Must be called on the title's main update thread (e.g., from `settings_asked`).
pub unsafe fn tick() {
    let god = GOD_MODE.load(Ordering::Relaxed);
    let never_wanted = NEVER_WANTED.load(Ordering::Relaxed);
    let veh_god = VEH_GOD_MODE.load(Ordering::Relaxed);
    let unlimited_ammo = UNLIMITED_AMMO.load(Ordering::Relaxed);
    let unlock_all_mode = UNLOCK_ALL_MODE.load(Ordering::Relaxed);
    let give_all_weapons = GIVE_ALL_WEAPONS.load(Ordering::Relaxed);
    let unlock_all_clothes = UNLOCK_ALL_CLOTHES.load(Ordering::Relaxed);
    let freeze_clock = FREEZE_CLOCK.load(Ordering::Relaxed);
    let spawn_active = SPAWN_ACTIVE.load(Ordering::Acquire);
    let teleport_active = TELEPORT_ACTIVE.load(Ordering::Acquire);
    let grant_active = GRANT_ACTIVE.load(Ordering::Acquire);
    let remove_active = REMOVE_ACTIVE.load(Ordering::Acquire);
    let has_continuous = god
        || never_wanted
        || veh_god
        || unlimited_ammo
        || unlock_all_mode
        || give_all_weapons
        || unlock_all_clothes
        || freeze_clock
        || spawn_active
        || teleport_active
        || grant_active
        || remove_active;

    // Handle countdown for async-commit balance / wanted refresh.
    let mut delayed_due = false;
    let rem = DELAYED_REFRESH_FRAMES.load(Ordering::Acquire);
    if rem > 0 {
        if rem == 1 {
            DELAYED_REFRESH_FRAMES.store(0, Ordering::Release);
            delayed_due = true;
        } else {
            DELAYED_REFRESH_FRAMES.store(rem - 1, Ordering::Release);
        }
    }

    let work_due = WORK_PENDING.load(Ordering::Acquire) && WORK_PENDING.swap(false, Ordering::AcqRel);
    if !work_due && !delayed_due && !has_continuous {
        return;
    }

    let frame = TICK_COUNTER.fetch_add(1, Ordering::Relaxed);
    let trainer = TRAINER_TARGETS.get();
    let money = MONEY_TARGETS.get();

    let ped = trainer.map_or(std::ptr::null_mut(), |t| unsafe { t.local_player_ped_ptr.read_volatile() });
    let veh = trainer.map_or(std::ptr::null_mut(), |t| unsafe { t.local_player_vehicle_ptr.read_volatile() });

    let mut async_status: Option<String> = None;

    // Continuous per-frame trainer toggles & async state machines (only while in-world).
    if let Some(t) = trainer {
        if !ped.is_null() {
            if god {
                let refresh_armor = frame % 30 == 0;
                unsafe {
                    heal_player(t, ped, refresh_armor);
                    if refresh_armor {
                        sync_player_invincible(t, true);
                    }
                }
            }
            if never_wanted && unsafe { read_wanted_stars(t, ped) } > 0 {
                unsafe { clear_wanted_now(t, ped) };
            }
            if veh_god && !veh.is_null() {
                if frame % 10 == 0 {
                    unsafe {
                        repair_vehicle_full(t, veh);
                        sync_vehicle_invincible(t, veh, true);
                    }
                }
            }
            if unlimited_ammo && frame % 30 == 0 {
                unsafe { sync_unlimited_ammo(t, ped, true) };
            }
            if (unlock_all_mode || give_all_weapons || unlock_all_clothes) && frame % 120 == 0 {
                let _ = unsafe { sweep_unlock_manager(t) };
            }
            if freeze_clock && frame % 30 == 0 {
                unsafe { t.clock_paused_ptr.write_volatile(1) };
            }
            if spawn_active {
                if let Some(msg) = unsafe { poll_vehicle_spawn(t) } {
                    async_status = Some(msg);
                }
            }
            if teleport_active {
                if let Some(msg) = unsafe { poll_teleport(t, veh) } {
                    async_status = Some(msg);
                }
            }
            if grant_active {
                if let Some(m) = money {
                    let inv_now = unsafe { (m.get_local_inventory)() };
                    if let Some(msg) = unsafe { poll_bulk_grant(t, m, inv_now, frame) } {
                        async_status = Some(msg);
                    }
                }
            }
            if remove_active {
                if let Some(m) = money {
                    let inv_now = unsafe { (m.get_local_inventory)() };
                    if let Some(msg) = unsafe { poll_bulk_remove(t, m, inv_now, frame) } {
                        async_status = Some(msg);
                    }
                }
            }
        }
    }

    if !work_due && !delayed_due && async_status.is_none() {
        return;
    }

    let amount = PENDING_ADD.swap(0, Ordering::AcqRel);
    let actions = PENDING_ACTIONS.swap(0, Ordering::AcqRel);

    let inv = money.map_or(std::ptr::null_mut(), |m| unsafe { (m.get_local_inventory)() });
    let in_world = !inv.is_null() || !ped.is_null();

    if !in_world {
        let next_gen = GENERATION.fetch_add(1, Ordering::AcqRel) + 1;
        if let Ok(mut g) = STATE.lock() {
            g.available = money.is_some();
            g.trainer_available = trainer.is_some();
            g.in_world = false;
            g.clock_valid = false;
            g.generation = next_gen;
            if amount > 0 || actions != 0 {
                g.status = "Not in game world yet — load a save first.".to_owned();
            } else {
                g.status = "Waiting for gameplay (load a save to use Mods).".to_owned();
            }
        }
        return;
    }

    let mut status_override: Option<String> = async_status;

    // 1. Cash addition
    if amount > 0 {
        if let Some(m) = money {
            if !inv.is_null() {
                back_up_saves_once();
                let invalid_id = unsafe { m.invalid_txn_id_ptr.read() };
                let mut txn_id: u32 = invalid_id;
                let flags: u8 = 0;
                unsafe {
                    (m.add_item)(
                        inv,
                        &mut txn_id,
                        CASH_ITEM_HASH,
                        amount,
                        CASH_ADD_REASON,
                        &flags,
                    );
                }
                if txn_id != invalid_id {
                    CASH_ADDED_TOTAL.fetch_add(amount, Ordering::AcqRel);
                    DELAYED_REFRESH_FRAMES.store(ASYNC_REFRESH_FRAMES, Ordering::Release);
                    tracing::info!(amount, txn_id, "money: added cash via CInventory::AddItem");
                    status_override = Some(format!(
                        "Added +{}! (Updating balance...)",
                        format_dollars(amount),
                    ));
                } else {
                    tracing::warn!(amount, "money: CInventory::AddItem returned invalid txn id");
                    status_override = Some("Cash add rejected (txn invalid).".to_owned());
                }
            }
        }
    }

    // 2. Trainer / world actions
    if actions != 0 {
        if let Some(t) = trainer {
            if actions & ACT_RESET_ALL_MODS != 0 {
                unsafe {
                    sync_player_invincible(t, false);
                    sync_max_wanted(t, false);
                    sync_vehicle_invincible(t, veh, false);
                    sync_unlimited_ammo(t, ped, false);
                    t.clock_time_scale_ptr.write_volatile(1.0);
                    (t.lock_mutex)(t.script_mutex_addr);
                    t.clock_paused_ptr.write_volatile(0);
                    (t.set_time_scale)(1.0);
                    t.freeze_weather_ptr.write_volatile(0);
                    t.weather_release_dur_ptr.write_volatile(0);
                    t.weather_release_pending_ptr.write_volatile(0);
                    t.weather_hold_until_ptr.write_volatile(0);
                    t.weather_override_type_ptr.write_volatile(u32::MAX);
                    t.rain_level_override_ptr.write_volatile(-1.0);
                    t.wetness_override_ptr.write_volatile(-1.0);
                    (t.clear_forced_weather)();
                    if let Some((orig_ci, orig_si)) = ORIG_SEASON.lock().ok().and_then(|mut g| g.take()) {
                        (t.set_weather_cycle_season_idx)(orig_ci, orig_si);
                    }
                    (t.unlock_mutex)(t.script_mutex_addr);
                }
                let relocked = unsafe { revert_unlock_manager(t) };
                if let Ok(mut g) = PENDING_GRANT.lock() {
                    g.take();
                }
                GRANT_ACTIVE.store(false, Ordering::Release);
                let mut to_remove: Vec<(u32, u32, i64)> = Vec::new();
                if let Ok(mut list) = GRANTED_CLOTHES.lock() {
                    to_remove.append(&mut *list);
                }
                if let Ok(mut list) = GRANTED_WEAPONS.lock() {
                    to_remove.append(&mut *list);
                }
                let cash_added = CASH_ADDED_TOTAL.swap(0, Ordering::AcqRel);
                if cash_added > 0 && !inv.is_null() {
                    let cur_id = unsafe { inventory_id(inv) }.unwrap_or(0);
                    to_remove.push((cur_id, CASH_ITEM_HASH, cash_added));
                }
                tracing::info!(
                    relocked,
                    items_to_remove = to_remove.len(),
                    cash_to_remove = cash_added,
                    "trainer: resetting all mods back to default pre-modded state"
                );
                if !to_remove.is_empty() {
                    status_override = Some(start_bulk_remove("all modded items & cash", to_remove));
                } else {
                    status_override = Some(format!(
                        "All mods reset to default ({relocked} catalog entries relocked)."
                    ));
                }
            }
            // The off side of a toggle never waits for a ped: it is what makes the toggle not last.
            if actions & ACT_SYNC_GOD_MODE != 0 {
                let enabled = GOD_MODE.load(Ordering::Acquire);
                unsafe {
                    sync_player_invincible(t, enabled);
                    if enabled && !ped.is_null() {
                        heal_player(t, ped, true);
                    }
                }
                tracing::info!(enabled, "trainer: god mode synced (invincible + health/armor/stamina)");
                status_override = Some(if enabled {
                    "God Mode ON (true invincibility + full health/armor/stamina).".to_owned()
                } else {
                    "God Mode OFF (invincibility disabled).".to_owned()
                });
            }
            if actions & ACT_SYNC_NEVER_WANTED != 0 {
                let enabled = NEVER_WANTED.load(Ordering::Acquire);
                unsafe {
                    sync_max_wanted(t, enabled);
                    if enabled && !ped.is_null() {
                        clear_wanted_now(t, ped);
                    }
                }
                tracing::info!(enabled, "trainer: never wanted synced (max wanted cap)");
                status_override = Some(if enabled {
                    "Never Wanted ON (max stars capped at 0, pursuit cleared).".to_owned()
                } else {
                    "Never Wanted OFF (normal 5-star wanted level restored).".to_owned()
                });
            }
            if actions & ACT_SYNC_VEH_GOD != 0 {
                let enabled = VEH_GOD_MODE.load(Ordering::Acquire);
                unsafe {
                    sync_vehicle_invincible(t, veh, enabled);
                    if enabled && !veh.is_null() {
                        repair_vehicle_full(t, veh);
                    }
                }
                tracing::info!(enabled, "trainer: vehicle god mode synced");
                status_override = Some(if enabled {
                    "Vehicle God Mode ON (explosion-proof + auto-repair).".to_owned()
                } else {
                    "Vehicle God Mode OFF.".to_owned()
                });
            }
            if actions & ACT_SYNC_UNLIMITED_AMMO != 0 {
                let enabled = UNLIMITED_AMMO.load(Ordering::Acquire);
                unsafe { sync_unlimited_ammo(t, ped, enabled) };
                tracing::info!(enabled, "trainer: unlimited ammo + no-reload clip synced");
                status_override = Some(if enabled {
                    "Unlimited Ammo ON (infinite reserve + no reload clip).".to_owned()
                } else {
                    "Unlimited Ammo OFF.".to_owned()
                });
            }
            if actions & ACT_SYNC_UNLOCK_ALL != 0 {
                let enabled = UNLOCK_ALL_MODE.load(Ordering::Acquire);
                if enabled {
                    back_up_saves_once();
                    let (touched, total) = unsafe { sweep_unlock_manager(t) };
                    tracing::info!(touched, total, "trainer: unlock all mode enabled");
                    status_override = Some(format!(
                        "Unlock All Mode ON ({touched} newly unlocked / {total} total items visible)."
                    ));
                } else {
                    let relocked = unsafe { revert_unlock_manager(t) };
                    tracing::info!(relocked, "trainer: unlock all mode disabled, this run's unlocks taken back");
                    status_override = Some(format!(
                        "Unlock All Mode OFF ({relocked} items locked again as they were)."
                    ));
                }
            }
            if actions & ACT_TP_WAYPOINT != 0 && !ped.is_null() {
                status_override = Some(unsafe { start_waypoint_teleport(t, veh) });
            }
            if actions & ACT_TP_FORWARD != 0 && !ped.is_null() {
                status_override = Some(unsafe { teleport_forward_now(t, veh) });
            }
            if actions & ACT_SAVE_POS != 0 && !ped.is_null() {
                status_override = Some(unsafe { save_position_now(t, veh) });
            }
            if actions & ACT_TP_SAVED != 0 && !ped.is_null() {
                let saved = SAVED_POS.lock().ok().and_then(|g| *g);
                if let Some([x, y, z]) = saved {
                    unsafe { start_pending_teleport(t, veh, "saved spot", x, y, z, Some(z)) };
                    status_override = Some(format!("Teleporting to saved spot ({:.0}, {:.0}, {:.0})...", x, y, z));
                } else {
                    status_override = Some("No saved position yet — use 'Save current position' first.".to_owned());
                }
            }
            if actions & ACT_TP_STRIP_CLUB != 0 && !ped.is_null() {
                let idx = STRIP_CLUB_IDX.load(Ordering::Acquire) % STRIP_CLUB_DESTS.len();
                let (name, x, y, z) = STRIP_CLUB_DESTS[idx];
                STRIP_CLUB_IDX.store((idx + 1) % STRIP_CLUB_DESTS.len(), Ordering::Release);
                unsafe { start_pending_teleport(t, veh, name, x, y, z, Some(z)) };
                status_override = Some(format!("Teleporting to {name} ({:.0}, {:.0}, {:.0})...", x, y, z));
            }
            if actions & ACT_REFILL_AMMO != 0 && !ped.is_null() {
                back_up_saves_once();
                let refilled = unsafe { (t.refill_current_weapon_ammo)(ped) } != 0;
                if let Some(m) = money {
                    let ammo_items = unsafe {
                        collect_item_db_items(t, |_, item_type, _| (item_type == ITEM_TYPE_AMMO).then_some(250))
                    };
                    if !ammo_items.is_empty() && !inv.is_null() {
                        let inv_id = unsafe { inventory_id(inv) }.unwrap_or(0);
                        let invalid_id = unsafe { m.invalid_txn_id_ptr.read() };
                        let flags: u8 = 0;
                        let mut added = 0usize;
                        let mut tracked: Vec<(u32, u32, i64)> = Vec::new();
                        for (hash, qty) in ammo_items {
                            let mut txn_id = invalid_id;
                            unsafe {
                                (m.add_item)(inv, &mut txn_id, hash, qty, SILENT_ITEM_REASON, &flags);
                            }
                            if txn_id != invalid_id {
                                added += 1;
                                tracked.push((inv_id, hash, qty));
                            }
                        }
                        if !tracked.is_empty() {
                            if let Ok(mut list) = GRANTED_WEAPONS.lock() {
                                list.extend(tracked);
                            }
                        }
                        tracing::info!(refilled, ammo_types = added, "trainer: refilled ammo");
                        status_override = Some(format!("Ammo refilled ({added} ammo types topped up)!"));
                    } else {
                        status_override = Some(if refilled {
                            "Refilled current weapon ammo!".to_owned()
                        } else {
                            "Equip a firearm to refill its clip.".to_owned()
                        });
                    }
                }
            }
            if actions & ACT_SYNC_GIVE_WEAPONS != 0 {
                let enabled = GIVE_ALL_WEAPONS.load(Ordering::Acquire);
                if enabled {
                    back_up_saves_once();
                    let (touched, _) = unsafe { sweep_unlock_manager(t) };
                    let owned: std::collections::HashSet<u32> = unsafe { collect_inventory_nodes(inv) }
                        .into_iter()
                        .map(|(_, h, _, _)| h)
                        .collect();
                    let items = unsafe {
                        collect_item_db_items(t, |hash, item_type, _| match item_type {
                            ITEM_TYPE_WEAPON if !owned.contains(&hash) => Some(1),
                            ITEM_TYPE_AMMO => Some(500),
                            _ => None,
                        })
                    };
                    tracing::info!(
                        unlocked = touched,
                        weapon_and_ammo_items = items.len(),
                        "trainer: Give All Weapons + Ammo ON"
                    );
                    status_override = Some(start_bulk_grant(
                        "weapons & ammo",
                        GrantKind::Weapons,
                        items,
                        EquipAfterGrant::None,
                    ));
                } else {
                    if let Ok(mut g) = PENDING_GRANT.lock() {
                        if g.as_ref().is_some_and(|p| p.kind == GrantKind::Weapons) {
                            g.take();
                            GRANT_ACTIVE.store(false, Ordering::Release);
                        }
                    }
                    let drained: Vec<(u32, u32, i64)> = GRANTED_WEAPONS
                        .lock()
                        .map(|mut l| std::mem::take(&mut *l))
                        .unwrap_or_default();
                    let relocked = if !UNLOCK_ALL_MODE.load(Ordering::Acquire)
                        && !UNLOCK_ALL_CLOTHES.load(Ordering::Acquire)
                    {
                        unsafe { revert_unlock_manager(t) }
                    } else {
                        0
                    };
                    tracing::info!(
                        removed_queued = drained.len(),
                        relocked,
                        "trainer: Give All Weapons + Ammo OFF"
                    );
                    if !drained.is_empty() {
                        status_override = Some(start_bulk_remove("added weapons & ammo", drained));
                    } else {
                        status_override = Some(format!(
                            "Give All Guns OFF ({relocked} catalog entries relocked)."
                        ));
                    }
                }
            }
            if actions & ACT_SYNC_UNLOCK_CLOTHES != 0 {
                let enabled = UNLOCK_ALL_CLOTHES.load(Ordering::Acquire);
                if enabled {
                    back_up_saves_once();
                    let (touched, total) = unsafe { sweep_unlock_manager(t) };
                    let wardrobe_before = unsafe { read_wardrobe_bucket_count(inv) };
                    let (items, is_female, total_wearables, skipped_filtered, skipped_owned) =
                        unsafe { collect_wardrobe_clothing_items(t, ped, inv) };
                    tracing::info!(
                        unlocked = touched,
                        unlock_total = total,
                        is_female = ?is_female,
                        wardrobe_bucket_before = ?wardrobe_before,
                        total_wearables,
                        skipped_filtered,
                        skipped_owned,
                        clothing_items = items.len(),
                        "trainer: Unlock All Clothes, Wearables, Hair & Beards ON"
                    );
                    if items.is_empty() {
                        status_override = Some(format!(
                            "All {} wearable clothes already unlocked ({} in wardrobe)!",
                            total_wearables.saturating_sub(skipped_filtered),
                            wardrobe_before.unwrap_or(0),
                        ));
                    } else {
                        status_override = Some(start_bulk_grant(
                            "clothes & wearables",
                            GrantKind::Clothes,
                            items,
                            EquipAfterGrant::None,
                        ));
                    }
                } else {
                    if let Ok(mut g) = PENDING_GRANT.lock() {
                        if g.as_ref().is_some_and(|p| p.kind == GrantKind::Clothes) {
                            g.take();
                            GRANT_ACTIVE.store(false, Ordering::Release);
                        }
                    }
                    let drained: Vec<(u32, u32, i64)> = GRANTED_CLOTHES
                        .lock()
                        .map(|mut l| std::mem::take(&mut *l))
                        .unwrap_or_default();
                    let relocked = if !UNLOCK_ALL_MODE.load(Ordering::Acquire)
                        && !GIVE_ALL_WEAPONS.load(Ordering::Acquire)
                    {
                        unsafe { revert_unlock_manager(t) }
                    } else {
                        0
                    };
                    tracing::info!(
                        removed_queued = drained.len(),
                        relocked,
                        "trainer: Unlock All Clothes OFF"
                    );
                    if !drained.is_empty() {
                        status_override = Some(start_bulk_remove("added clothes & cosmetics", drained));
                    } else {
                        status_override = Some(format!(
                            "Unlock All Clothes OFF ({relocked} catalog entries relocked)."
                        ));
                    }
                }
            }
            if actions & ACT_CYCLE_HAIR != 0 {
                if let Some(m) = money {
                    status_override = Some(unsafe {
                        cycle_owned_category(t, m, inv, EquipAfterGrant::Hair, true)
                    });
                }
            }
            if actions & ACT_CYCLE_BEARD != 0 {
                if let Some(m) = money {
                    status_override = Some(unsafe {
                        cycle_owned_category(t, m, inv, EquipAfterGrant::Beard, true)
                    });
                }
            }
            if actions & ACT_CYCLE_WEARABLE != 0 {
                if let Some(m) = money {
                    status_override = Some(unsafe {
                        cycle_owned_category(t, m, inv, EquipAfterGrant::Wearable, true)
                    });
                }
            }
            if actions & ACT_HEAL_ALL != 0 {
                if !ped.is_null() && unsafe { heal_player(t, ped, true) } {
                    tracing::info!("trainer: refilled health, armor & stamina");
                    status_override = Some("Health, armor & stamina refilled!".to_owned());
                } else {
                    status_override = Some("Cannot heal right now (player dead or unavailable).".to_owned());
                }
            }
            if actions & ACT_REPAIR_VEH != 0 {
                if !veh.is_null() {
                    unsafe { repair_vehicle_full(t, veh) };
                    tracing::info!("trainer: repaired current vehicle");
                    status_override = Some("Vehicle fully repaired!".to_owned());
                } else {
                    status_override = Some("Get inside a vehicle first to repair it.".to_owned());
                }
            }
            if actions & ACT_CLEAR_WANTED != 0 && !ped.is_null() {
                unsafe { clear_wanted_now(t, ped) };
                DELAYED_REFRESH_FRAMES.store(ASYNC_REFRESH_FRAMES, Ordering::Release);
                tracing::info!("trainer: cleared wanted level");
                status_override = Some("Wanted level cleared!".to_owned());
            }
            if actions & ACT_RAISE_WANTED != 0 && !ped.is_null() {
                unsafe { (t.raise_wanted)(ped) };
                DELAYED_REFRESH_FRAMES.store(ASYNC_REFRESH_FRAMES, Ordering::Release);
                tracing::info!("trainer: raised wanted level");
                status_override = Some("Wanted level raised (+1 star).".to_owned());
            }
            if actions & ACT_ADVANCE_TIME_2H != 0 {
                let weather = unsafe { current_weather(t) };
                unsafe {
                    (t.lock_mutex)(t.script_mutex_addr);
                    (t.add_seconds)(t.clock_ptr, 7200);
                    (t.unlock_mutex)(t.script_mutex_addr);
                    restore_weather(t, weather);
                }
                if let Some((h, m)) = unsafe { read_clock(t) } {
                    tracing::info!(hour = h, minute = m, "trainer: advanced time +2h");
                    status_override = Some(format!("Advanced clock +2h -> {h:02}:{m:02}"));
                } else {
                    status_override = Some("Advanced clock by +2 hours.".to_owned());
                }
            }
            if actions & ACT_SET_TIME_PRESET != 0 {
                let idx = TIME_PRESET_IDX.load(Ordering::Acquire) % TIME_PRESETS.len();
                let (label, hour, minute) = TIME_PRESETS[idx];
                let weather = unsafe { current_weather(t) };
                unsafe {
                    (t.lock_mutex)(t.script_mutex_addr);
                    let mut dt = t.clock_ptr.read_unaligned();
                    dt.hour = hour;
                    dt.minute = minute;
                    dt.second = 0;
                    dt.ms = 0;
                    t.clock_ptr.write_unaligned(dt);
                    (t.unlock_mutex)(t.script_mutex_addr);
                    restore_weather(t, weather);
                }
                tracing::info!(hour, minute, label, weather_kept = ?weather, "trainer: set time of day");
                status_override = Some(format!("Time set to {label} (weather kept; Reset weather lets it change)."));
            }
            if actions & ACT_SET_CLOCK_SPEED != 0 {
                let idx = CLOCK_SPEED_IDX.load(Ordering::Acquire) % CLOCK_SPEEDS.len();
                let scale = CLOCK_SPEEDS[idx];
                unsafe { t.clock_time_scale_ptr.write_volatile(scale) };
                tracing::info!(scale, "trainer: set clock speed");
                status_override = Some(format!("Clock speed set to {}.", format_speed(scale)));
            }
            if actions & ACT_SET_GAME_SPEED != 0 {
                let idx = GAME_SPEED_IDX.load(Ordering::Acquire) % GAME_SPEEDS.len();
                let (label, scale) = GAME_SPEEDS[idx];
                unsafe {
                    (t.lock_mutex)(t.script_mutex_addr);
                    (t.set_time_scale)(scale);
                    (t.unlock_mutex)(t.script_mutex_addr);
                }
                tracing::info!(scale, label, "trainer: set game speed (SET_TIME_SCALE)");
                status_override = Some(format!("Game speed -> {label}"));
            }
            if actions & ACT_SYNC_FREEZE_CLOCK != 0 {
                let frozen = FREEZE_CLOCK.load(Ordering::Acquire);
                unsafe {
                    (t.lock_mutex)(t.script_mutex_addr);
                    t.clock_paused_ptr.write_volatile(u8::from(frozen));
                    (t.unlock_mutex)(t.script_mutex_addr);
                }
                tracing::info!(frozen, "trainer: clock freeze toggled");
                status_override = Some(if frozen {
                    "Game clock frozen.".to_owned()
                } else {
                    "Game clock resumed.".to_owned()
                });
            }
            if actions & ACT_NEXT_WEATHER != 0 {
                let count = unsafe { t.weather_count_ptr.read_volatile() };
                if count > 0 {
                    let preset_slot = WEATHER_PRESET_IDX.load(Ordering::Acquire) % WEATHER_PRESETS.len();
                    let label = WEATHER_PRESETS[preset_slot];
                    let presets = unsafe { discover_weather_presets(t) };
                    let target_idx = presets[preset_slot].unwrap_or_else(|| {
                        let cur = unsafe { t.weather_prev_type_ptr.read_volatile() };
                        if cur < count { (cur + 1) % count } else { 0 }
                    });
                    // Clear dry wetness override if switching to a rainy/stormy preset.
                    if preset_slot >= 4 && RAIN_PRESET_IDX.load(Ordering::Acquire) == 1 {
                        RAIN_PRESET_IDX.store(0, Ordering::Release);
                        unsafe {
                            t.rain_level_override_ptr.write_volatile(-1.0);
                            t.wetness_override_ptr.write_volatile(-1.0);
                        }
                    }
                    let live_rain = unsafe {
                        (t.lock_mutex)(t.script_mutex_addr);
                        // Match `MISC::SET_WEATHER_TYPE` (`0x3E950F0` -> `0x2370E20(1)`) and clear any
                        // active region/mission weather override before persisting the new weather.
                        t.freeze_weather_ptr.write_volatile(0);
                        t.weather_release_dur_ptr.write_volatile(0);
                        t.weather_release_pending_ptr.write_volatile(0);
                        t.weather_hold_until_ptr.write_volatile(0);
                        t.weather_override_type_ptr.write_volatile(u32::MAX);
                        (t.set_weather_now_persist)(target_idx, 1);
                        let live_rain = t.weather_live_rain_ptr.read_volatile();
                        (t.unlock_mutex)(t.script_mutex_addr);
                        live_rain
                    };
                    FREEZE_WEATHER.store(false, Ordering::Release);
                    tracing::info!(
                        preset = label,
                        weather_idx = target_idx,
                        weather_count = count,
                        live_rain,
                        "trainer: set weather preset"
                    );
                    status_override = Some(format!(
                        "Weather -> {label} (#{}/{count}, persisted).",
                        target_idx + 1
                    ));
                } else {
                    status_override = Some("Weather system not initialized yet.".to_owned());
                }
            }
            if actions & ACT_CYCLE_SEASON != 0 {
                back_up_saves_once();
                status_override = Some(unsafe { cycle_season_now(t) });
            }
            if actions & ACT_SET_RAIN_LEVEL != 0 {
                let idx = RAIN_PRESET_IDX.load(Ordering::Acquire) % RAIN_PRESETS.len();
                let (label, level) = RAIN_PRESETS[idx];
                unsafe {
                    t.rain_level_override_ptr.write_volatile(level);
                    t.wetness_override_ptr.write_volatile(level);
                }
                tracing::info!(level, label, "trainer: set road wetness & puddle override");
                status_override = Some(format!("Road wetness & puddles -> {label}"));
            }
            if actions & ACT_SYNC_FREEZE_WEATHER != 0 {
                let frozen = FREEZE_WEATHER.load(Ordering::Acquire);
                unsafe { t.freeze_weather_ptr.write_volatile(u8::from(frozen)) };
                tracing::info!(frozen, "trainer: weather freeze toggled");
                status_override = Some(if frozen {
                    "Weather frozen.".to_owned()
                } else {
                    "Weather unfrozen.".to_owned()
                });
            }
            if actions & ACT_RESET_WEATHER != 0 {
                unsafe {
                    (t.lock_mutex)(t.script_mutex_addr);
                    t.freeze_weather_ptr.write_volatile(0);
                    t.weather_release_dur_ptr.write_volatile(0);
                    t.weather_release_pending_ptr.write_volatile(0);
                    t.weather_hold_until_ptr.write_volatile(0);
                    t.weather_override_type_ptr.write_volatile(u32::MAX);
                    t.rain_level_override_ptr.write_volatile(-1.0);
                    t.wetness_override_ptr.write_volatile(-1.0);
                    (t.clear_forced_weather)();
                    if let Some((orig_ci, orig_si)) = ORIG_SEASON.lock().ok().and_then(|mut g| g.take()) {
                        (t.set_weather_cycle_season_idx)(orig_ci, orig_si);
                    }
                    (t.unlock_mutex)(t.script_mutex_addr);
                }
                tracing::info!("trainer: reset dynamic weather and wetness override");
                status_override = Some("Reset to natural dynamic weather & auto wetness.".to_owned());
            }
            if actions & ACT_SPAWN_VEHICLE != 0 {
                status_override = Some(unsafe { start_vehicle_spawn(t, veh) });
            }
        }
    }

    // 3. Publish fresh snapshot for the F10 Mods overlay
    let (wallet, bank, total) = if let Some(m) = money {
        if !inv.is_null() {
            unsafe {
                (
                    (m.get_local_wallet_cash)(),
                    (m.get_local_bank_cash)(),
                    (m.get_local_total_cash)(),
                )
            }
        } else {
            (0, 0, 0)
        }
    } else {
        (0, 0, 0)
    };

    let (wanted_stars, clock_hm, weather_idx, weather_count, active_cycle_idx, active_season_idx, season_count) =
        if let Some(t) = trainer {
            let count = unsafe { t.weather_count_ptr.read_volatile() };
            let cur = unsafe { t.weather_prev_type_ptr.read_volatile() };
            let (ci, si, sc) = unsafe { read_season_info(t) };
            (
                unsafe { read_wanted_stars(t, ped) },
                unsafe { read_clock(t) },
                if count > 0 { cur % count } else { 0 },
                count,
                ci,
                si,
                sc,
            )
        } else {
            (0, None, 0, 0, 0, 0, 0)
        };

    let next_gen = GENERATION.fetch_add(1, Ordering::AcqRel) + 1;
    if let Ok(mut g) = STATE.lock() {
        g.available = money.is_some();
        g.trainer_available = trainer.is_some();
        g.in_world = true;
        g.wallet = wallet;
        g.bank = bank;
        g.total = total;
        g.wanted_stars = wanted_stars;
        g.in_vehicle = !veh.is_null();
        g.weather_idx = weather_idx;
        g.weather_count = weather_count;
        g.active_cycle_idx = active_cycle_idx;
        g.active_season_idx = active_season_idx;
        g.season_count = season_count;
        if let Some((h, m)) = clock_hm {
            g.clock_hour = h;
            g.clock_minute = m;
            g.clock_valid = true;
        } else {
            g.clock_valid = false;
        }
        if let Some(msg) = status_override {
            // Every action's result as the F10 Mods tab shows it, so a run's log says what each did.
            if msg != g.status {
                tracing::info!(status = %msg, "trainer: result");
            }
            g.status = msg;
        } else if delayed_due {
            g.status = format!(
                "Updated! Cash: {} | Total: {} | Stars: {}",
                format_dollars(wallet),
                format_dollars(total),
                wanted_stars,
            );
        } else if g.status.is_empty() || g.status.starts_with("Waiting for gameplay") {
            g.status = format!("Wallet: {} | Bank: {}", format_dollars(wallet), format_dollars(bank));
        }
        g.generation = next_gen;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_dollar_amounts_with_commas() {
        assert_eq!(format_dollars(0), "$0");
        assert_eq!(format_dollars(500), "$500");
        assert_eq!(format_dollars(1_000), "$1,000");
        assert_eq!(format_dollars(100_000), "$100,000");
        assert_eq!(format_dollars(1_234_567), "$1,234,567");
        assert_eq!(format_dollars(-25_000), "-$25,000");
    }

    #[test]
    fn formats_clock_speeds_cleanly() {
        assert_eq!(format_speed(1.0), "1x");
        assert_eq!(format_speed(0.25), "0.25x");
        assert_eq!(format_speed(5.0), "5x");
        assert_eq!(format_speed(20.0), "20x");
    }

    #[test]
    fn actions_and_toggles_reject_when_uninstalled() {
        assert!(!available());
        assert!(!trainer_available());
        assert!(queue_add(1_000).is_err());
        assert!(queue_action(Action::ResetAllMods).is_err());
        assert!(queue_action(Action::HealAll).is_err());
        assert!(queue_action(Action::TeleportWaypoint).is_err());
        assert!(queue_action(Action::TeleportStripClub).is_err());
        for &(name, x, y, z) in &STRIP_CLUB_DESTS {
            assert!(!name.is_empty());
            assert!(x.is_finite() && y.is_finite() && z.is_finite());
        }
        assert!(queue_action(Action::CycleHairStyle).is_err());
        assert!(queue_action(Action::CycleGameSpeed).is_err());
        assert!(toggle(Toggle::GodMode).is_err());
        assert!(toggle(Toggle::UnlimitedAmmo).is_err());
        assert!(toggle(Toggle::UnlockAllMode).is_err());
        assert!(toggle(Toggle::GiveAllWeapons).is_err());
        assert!(toggle(Toggle::UnlockAllClothes).is_err());
        assert!(toggle(Toggle::NudeStrippers).is_err());
        // Snapshot tracks personal::nude_strippers_enabled() and active_mod_count cleanly.
        crate::personal::set_nude_strippers(true);
        let s_on = snapshot();
        assert!(s_on.nude_strippers);
        assert!(s_on.active_mod_count >= 1);
        crate::personal::set_nude_strippers(false);
        let s_off = snapshot();
        assert!(!s_off.nude_strippers);
    }

    #[test]
    fn bulk_remove_appends_when_already_pending() {
        if let Ok(mut g) = PENDING_REMOVE.lock() {
            g.take();
        }
        REMOVE_ACTIVE.store(false, Ordering::Release);
        let msg1 = start_bulk_remove("clothes", vec![(0xC000_0002, 0x1111, 1)]);
        assert!(msg1.contains("1 clothes"));
        assert!(REMOVE_ACTIVE.load(Ordering::Acquire));
        let msg2 = start_bulk_remove("weapons", vec![(0xC000_0002, 0x2222, 1), (0xC000_0002, 0x3333, 500)]);
        assert!(msg2.contains("3 weapons"));
        if let Ok(mut g) = PENDING_REMOVE.lock() {
            let pending = g.take().expect("pending remove should exist");
            assert_eq!(pending.items.len(), 3);
        }
        REMOVE_ACTIVE.store(false, Ordering::Release);
    }

    #[test]
    fn cheat_vehicle_hashes_are_unique_and_nonzero() {
        let mut sorted = CHEAT_VEHICLES.to_vec();
        for &h in &sorted {
            assert_ne!(h, 0);
        }
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), CHEAT_VEHICLES.len());
    }

    /// Turning Unlock All off takes back exactly the bits the sweeps set: what the title had
    /// unlocked or shown before stays, and a second sweep's additions are taken back too.
    /// Negative restriction flags (`UNLOCK_WARDROBE_RESTRICT` `0xFB48_8E67`) are NEVER set;
    /// if originally set they are cleared while active and restored on revert.
    #[test]
    fn unlock_sweeps_are_taken_back_and_keep_the_titles_own() {
        let mut states = [0x00u8, 0x02, 0x06, 0x01, 0x00, 0x02];
        let hashes = [11u32, 22, 33, 44, 0, UNLOCK_WARDROBE_RESTRICT];
        let slots: Vec<UnlockSlot> = hashes
            .iter()
            .zip(states.iter_mut())
            .map(|(&hash, state)| UnlockSlot { hash, _pad: 0, state_ptr: state })
            .collect();
        let mut added = HashMap::new();
        let mut cleared = HashMap::new();
        let ((touched, total), restrict_orig) =
            unsafe { sweep_slots(slots.as_ptr(), slots.len(), &mut added, &mut cleared) };
        // The hash-0 entry is no entry; 33 had both bits already; UNLOCK_WARDROBE_RESTRICT was cleared.
        assert_eq!((touched, total), (4, 5));
        assert_eq!(restrict_orig, Some(0x02));
        assert_eq!(
            unsafe { slots.iter().map(|s| *s.state_ptr).collect::<Vec<_>>() },
            [0x06, 0x06, 0x06, 0x07, 0x00, 0x00]
        );
        assert_eq!(
            unsafe { sweep_slots(slots.as_ptr(), slots.len(), &mut added, &mut cleared) }.0.0,
            0
        );
        let reverted = unsafe { revert_slots(slots.as_ptr(), slots.len(), &mut added, &mut cleared) };
        assert_eq!(reverted, 4);
        assert_eq!(
            unsafe { slots.iter().map(|s| *s.state_ptr).collect::<Vec<_>>() },
            [0x00, 0x02, 0x06, 0x01, 0x00, 0x02]
        );
        assert!(added.is_empty());
        assert!(cleared.is_empty());
        assert_eq!(unsafe { revert_slots(slots.as_ptr(), slots.len(), &mut added, &mut cleared) }, 0);
    }

    #[test]
    fn wardrobe_restrict_flag_starts_zero_and_stays_zero() {
        let mut states = [0x00u8];
        let slots = [UnlockSlot {
            hash: UNLOCK_WARDROBE_RESTRICT,
            _pad: 0,
            state_ptr: states.as_mut_ptr(),
        }];
        let mut added = HashMap::new();
        let mut cleared = HashMap::new();
        let ((touched, total), restrict_orig) =
            unsafe { sweep_slots(slots.as_ptr(), slots.len(), &mut added, &mut cleared) };
        assert_eq!((touched, total), (0, 1));
        assert_eq!(restrict_orig, Some(0x00));
        assert_eq!(states[0], 0x00, "0xFB488E67 must NEVER be unlocked by sweep_slots");
        assert!(added.is_empty());
        assert!(cleared.is_empty());
    }

    #[test]
    fn info_tags_match_gender_clothing_hashes() {
        let pairs: [[u32; 2]; 2] = [[0x1111_2222, 0], [TAG_CLOTHING_FEMALE, 1]];
        let mut entry = [0u8; 0x68];
        unsafe {
            entry.as_mut_ptr().add(0x38).cast::<*const [u32; 2]>().write_unaligned(pairs.as_ptr());
            entry.as_mut_ptr().add(0x40).cast::<u16>().write_unaligned(2);
        }
        assert!(unsafe { item_db_entry_info_tags_contain(entry.as_ptr(), TAG_CLOTHING_FEMALE) });
        assert!(!unsafe { item_db_entry_info_tags_contain(entry.as_ptr(), TAG_CLOTHING_MALE) });
    }

    #[test]
    fn save_backup_names_carry_the_utc_time() {
        assert_eq!(utc_stamp(0), "19700101-000000Z");
        // 2026-12-15 16:20:15 UTC.
        assert_eq!(utc_stamp(1_797_351_615), "20261215-162015Z");
        // A leap day.
        assert_eq!(utc_stamp(951_782_400), "20000229-000000Z");
    }

    #[test]
    fn copy_dir_copies_the_tree() {
        let root = std::env::temp_dir().join(format!("larp-copy-dir-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let from = root.join("saves");
        std::fs::create_dir_all(from.join("a/b")).unwrap();
        std::fs::write(from.join("top"), b"1").unwrap();
        std::fs::write(from.join("a/b/deep"), b"22").unwrap();
        let to = root.join("saves-before-mods");
        assert_eq!(copy_dir(&from, &to).unwrap(), 2);
        assert_eq!(std::fs::read(to.join("a/b/deep")).unwrap(), b"22");
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// The first 32 name hashes of the live weather table (build 1.0.2.1, `trainer: weather
    /// table entry` lines): each preset finds its base type, none the alias resolver's variants.
    #[test]
    fn weather_presets_take_the_base_types_of_the_table() {
        let hashes = [
            0xf5a8_7b65, 0x614a_1f91, 0x5974_e8e5, 0xd61b_de01, 0x30fd_af5c, 0xbb89_8d2d, 0x19d4_f1d9, 0x995c_7f44,
            0x54a6_9840, 0xb677_829f, 0x7c1c_4a13, 0x320d_0951, 0xe726_79d5, 0x75a9_e268, 0xb17f_6111, 0xa528_5968,
            0xcd48_9a71, 0x631a_746f, 0x6014_de95, 0xcf3a_0f21, 0x8063_d721, 0x57f5_3c65, 0x600e_b461, 0x9b48_e592,
            0x9033_ff87, 0x6563_ba05, 0x4c62_4f34, 0x7447_68b7, 0xe606_165b, 0xa3b4_9346, 0xbca2_f75c, 0x5ebc_0df0,
        ];
        // Sunny, Partly Cloudy, Overcast, Foggy, Light Rain (DRIZZLE), Heavy Rain (RAIN),
        // Thunderstorm, Hurricane: SANDSTORM (14) and HAIL (13) are never taken.
        assert_eq!(
            presets_by_table_hash(&hashes),
            [Some(1), Some(4), Some(5), Some(3), Some(7), Some(8), Some(10), Some(11)]
        );
        // A name missing from the table falls to the next one, and no entry serves two presets.
        let mut no_sunny = hashes;
        no_sunny[1] = 0;
        assert_eq!(presets_by_table_hash(&no_sunny)[0], Some(0));
        assert_eq!(presets_by_table_hash(&[]), [None; 8]);
    }

    #[test]
    fn joaat_category_constants_match_lowercase_names() {
        assert_eq!(ITEM_TYPE_CLOTHING, joaat_lower("CLOTHING"));
        assert_eq!(ITEM_TYPE_COSMETIC, joaat_lower("COSMETIC"));
        assert_eq!(ITEM_TYPE_WEAPON, joaat_lower("WEAPON"));
        assert_eq!(ITEM_TYPE_AMMO, joaat_lower("AMMO"));
        assert_eq!(SLOT_HAIR, joaat_lower("HAIR"));
        assert_eq!(SLOT_BEARD, joaat_lower("BEARD"));
        assert_eq!(SLOT_PLCLTH_HAIR, joaat_lower("PlClthHair"));
        assert_eq!(SLOT_PLCLTH_OUTFIT, joaat_lower("PlClthOutfit"));
        assert_eq!(SLOT_PLCLTH_TOPS, joaat_lower("PlClthTops"));
        assert_eq!(SLOT_PLCLTH_BOTTOMS, joaat_lower("PlClthBottoms"));
        assert_eq!(SLOT_PLCLTH_FEET, joaat_lower("PlClthFeet"));
        assert_eq!(SLOT_PLCLTH_ACCS, joaat_lower("PlClthAccs"));
        assert_eq!(SLOT_PLCLTH_HEAD, joaat_lower("PlClthHead"));
        assert_eq!(SLOT_PLCLTH_COSMETICS, joaat_lower("PlClthCosmetics"));
        assert_eq!(SLOT_OUTFIT, joaat_lower("OUTFIT"));
        assert_eq!(SLOT_HAT, joaat_lower("HAT"));
        assert_eq!(SLOT_MASK, joaat_lower("MASK"));
        assert_eq!(SLOT_GLASSES, joaat_lower("GLASSES"));
        assert_eq!(SLOT_SHOES, joaat_lower("SHOES"));
        // Canonical weather hashes verified against live gameplay log & binary.
        assert_eq!(joaat_lower("HIGHPRESSURE"), 0xF5A8_7B65);
        assert_eq!(joaat_lower("CLOUDS"), 0x30FD_AF5C);
        assert_eq!(joaat_lower("FOG"), 0xD61B_DE01);
        assert_eq!(joaat_lower("RAIN"), 0x54A6_9840);
        assert_eq!(joaat_lower("THUNDERSTORM"), 0x7C1C_4A13);
        assert_eq!(joaat_lower("HAIL"), 0x75A9_E268);
        assert_eq!(joaat_lower("SANDSTORM"), 0xB17F_6111);
    }

    #[test]
    fn tag2_secondary_slot_word_matches_hair_and_beard() {
        // Mirrors `title+0x0D55331`, where `SLOT_HAIR` / `SLOT_BEARD` live at
        // element `[1]` (`+0x04`) of the `[u32; 3]` tag2 record, not `[0]`.
        let mut tag_set = [0u8; 0x40];
        let tag2_records: [[u32; 3]; 1] = [[0x1234_5678, SLOT_HAIR, 0]];
        unsafe {
            tag_set.as_mut_ptr().add(0x18).cast::<*const [u32; 3]>().write_unaligned(tag2_records.as_ptr());
            tag_set.as_mut_ptr().add(0x20).cast::<u16>().write_unaligned(1);
        }
        let mut entry = [0u8; 0x68];
        unsafe {
            entry.as_mut_ptr().add(0x08).cast::<*const u8>().write_unaligned(tag_set.as_ptr());
        }
        assert!(unsafe { item_db_entry_has_any_tag(entry.as_ptr(), &[SLOT_HAIR]) });
        assert!(!unsafe { item_db_entry_has_any_tag(entry.as_ptr(), &[SLOT_BEARD]) });
    }

    #[test]
    fn season_labels_cover_all_eight_subseasons() {
        let expected = [
            (0, 0, "Early Winter (1a)"),
            (0, 1, "Late Winter (1b)"),
            (1, 0, "Early Spring (2a)"),
            (1, 1, "Late Spring (2b)"),
            (2, 0, "Early Summer (3a)"),
            (2, 1, "Late Summer (3b)"),
            (3, 0, "Early Fall (4a)"),
            (3, 1, "Late Fall (4b)"),
        ];
        for (ci, si, name) in expected {
            assert_eq!(season_label(ci, si), name);
        }
    }
}
