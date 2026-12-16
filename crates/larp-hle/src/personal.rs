//! **PERSONAL** quick-select wheel tab & live per-piece declothing mod for GTA VI (`1.0.2.1`).
//!
//! - Appends a third **PERSONAL** tab alongside the title's native **WEAPONS** and **ITEMS**
//!   tabs whenever the quick-select radial wheel (`HUD_QUICK_SELECT`) is opened with `LB`/`Tab`.
//! - Cycles cleanly `WEAPONS -> ITEMS -> PERSONAL -> WEAPONS` via `RB` (or `E` on M&K).
//! - Lets the player toggle individual clothing layers off and back on (Outerwear, Shirt/Top,
//!   Bra/Undertop, Accessories, Shoes & Socks, Underwear, Pants/Bottoms, plus Strip All / Restore All)
//!   using live outfit collections on the title's script thread (`scrThread_interp`).
//! - Automatically attaches skin-tone-matched bare upper/lower anatomy layers for adult playable
//!   characters (Lucia & Jason) when an upper or lower zone is fully uncovered, and strictly
//!   refuses to modify outfits containing any child wardrobe item.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicUsize, Ordering};
use std::sync::{LazyLock, Mutex, OnceLock};
use std::time::{Duration, Instant};

use larp_gpu::overlay::personal::{
    PersonalWheelSnapshot, SlotKind, SlotSnapshot, SlotStatus, WheelMode,
};

use crate::personal_catalog as cat;

// ---------------------------------------------------------------------------
// Verified GTA VI 1.0.2.1 RVAs & entry-byte signatures
// ---------------------------------------------------------------------------

/// `scrThread_interp` (runs on the title's script thread with valid TLS & `scrCodeFrame`).
pub const SCRIPT_TICK_RVA: usize = 0x03DE_2550;
pub const SCRIPT_TICK_PROLOGUE: &[u8] = &[
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xEC, 0xD8,
    0x04, 0x00, 0x00,
];

// Script native handler RVAs (from VISE 1.0.2.1 profile).
const NAT_PLAYER_PED_ID: usize = 0x0450_4480;
const NAT_GET_PLAYER_CHARACTER_HASH: usize = 0x0450_0A90;
const NAT_DOES_ENTITY_EXIST: usize = 0x03C0_7510;
const NAT_IS_PED_A_PLAYER: usize = 0x04BC_FB50;
const NAT_IS_PED_HUMAN: usize = 0x04BD_0A10;
const NAT_IS_PED_MALE: usize = 0x04BD_10A0;
const NAT_REQUEST_OUTFIT_COLLECTION: usize = 0x03E8_F4A0;
const NAT_COPY_PED_OUTFIT_TO_COLLECTION: usize = 0x03E8_3710;
const NAT_INSERT_OUTFIT_COLLECTION_ITEM: usize = 0x03E8_2810;
const NAT_RELEASE_OUTFIT_COLLECTION: usize = 0x03E8_EE50;
const NAT_GET_APPEARANCE_OF_OUTFIT_COLLECTION: usize = 0x03E8_4BB0;
const NAT_HAS_OUTFIT_REQUEST_LOADED: usize = 0x03E8_9020;
const NAT_APPLY_INVENTORY_ITEM_TO_PED: usize = 0x03E8_2A30;
const NAT_FORCE_APPLY_OUTFIT_AND_OV_FROM_COLL: usize = 0x03E8_45B0;
const NAT_FORCE_APPLY_OUTFIT_FROM_COLL: usize = 0x03E8_4630;

// Direct engine function RVAs + entry signatures.
const RVA_OUTFIT_LOOKUP: usize = 0x0277_2490;
const SIG_OUTFIT_LOOKUP: &[u8] = &[0x0F, 0xB7, 0xC1, 0x3B, 0x05, 0x3B, 0x10, 0x13];
const RVA_LOCK_ENTER: usize = 0x0000_4B40;
const SIG_LOCK_ENTER: &[u8] = &[0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53];
const RVA_LOCK_LEAVE: usize = 0x04D9_DAB0;
const SIG_LOCK_LEAVE: &[u8] = &[0x48, 0x8B, 0x01, 0xFF, 0x49, 0x10, 0x75, 0x2A];
const RVA_OUTFIT_REQUEST: usize = 0x0279_93D0;
const SIG_OUTFIT_REQUEST: &[u8] = &[0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x81, 0xEC];
const RVA_CT_PIECE: usize = 0x03E4_9960;
const SIG_CT_PIECE: &[u8] = &[0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x20, 0x89];
const RVA_CT_ENABLE: usize = 0x0277_6A40;
const SIG_CT_ENABLE: &[u8] = &[0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x53, 0x48];
const RVA_CT_DISABLE: usize = 0x0277_45D0;
const SIG_CT_DISABLE: &[u8] = &[0x56, 0x48, 0x83, 0xEC, 0x20, 0x8B, 0x35, 0x01];
const RVA_ITEMDEF_FIND: usize = 0x00B1_ED80;
const SIG_ITEMDEF_FIND: &[u8] = &[0x56, 0x57, 0x48, 0x83, 0xEC, 0x28, 0x89, 0xD6];
const RVA_ARCHETYPE_FROM_HASH: usize = 0x000B_F810;
const SIG_ARCHETYPE_FROM_HASH: &[u8] = &[0x56, 0x57, 0x55, 0x53, 0x48, 0x85, 0xC9, 0x74];
const RVA_MODEL_REQUEST: usize = 0x007A_0F90;
const SIG_MODEL_REQUEST: &[u8] = &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54];
const RVA_MODEL_REQUEST_RELEASE: usize = 0x052D_56F0;
const SIG_MODEL_REQUEST_RELEASE: &[u8] = &[0x56, 0x48, 0x83, 0xEC, 0x20, 0x0F, 0xB7, 0x01];
const RVA_PED_OUTFIT_LIST: usize = 0x00FB_4C70;
const SIG_PED_OUTFIT_LIST: &[u8] = &[0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x20, 0x48];
const RVA_PED_OUTFIT_ID: usize = 0x0075_E940;
const SIG_PED_OUTFIT_ID: &[u8] = &[0x56, 0x48, 0x83, 0xEC, 0x20, 0x48, 0xB8, 0x00];
const RVA_PED_OUTFIT_LOADED: usize = 0x0032_AC60;
const SIG_PED_OUTFIT_LOADED: &[u8] = &[0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC];
const RVA_ENTITY_TO_GUID: usize = 0x002A_6520;

// Globals.
const RVA_OUTFIT_LOCK: usize = 0x0789_5AB8;
const RVA_CT_SET: usize = 0x078A_94D8;
const RVA_ITEMDEF_REGISTRY: usize = 0x0ABB_75A0;
const RVA_APPAREL_CATALOG: usize = 0x0AB5_66C0;
const RVA_ARCHETYPE_MAP: usize = 0x076D_5CD0;
const RVA_PED_POOL_PTR: usize = 0x0ABB_6918;
/// PE `_tls_index` for title build 1.0.2.1.
const RVA_GAME_TLS_INDEX: usize = 0x06E0_8B2C;

/// Verified GTA VI `1.0.2.1` adult female stripper & club dancer ped model hashes
/// (from `ped_catalog_data.hpp`).
pub const FEMALE_STRIPPER_MODELS: &[u64] = &[
    0x56B0_67BC_55B5_3E42, // s_f_x_pg_stripclubdancers_00 (Jack of Hearts / strip club dancers)
    0xFCEB_0D55_B80D_CC92, // s_f_y_aa_dancernine1nine_00 (NINE1NINE club dancers)
    0xE40E_6405_A4E8_DE3C, // s_f_y_aa_dancernine1ninecuban_00 (NINE1NINE Cuban dancers)
    0x7591_E369_2BC9_A4F6, // cs_bar_dancer (Bar dancer)
    0xE4E6_C122_9DE1_FF1F, // cs_courtney_maypole (Courtney Maypole)
];

/// Returns true if `model_hash` is a verified adult female stripper / club dancer ped model.
#[inline]
pub fn is_female_stripper_model(model_hash: u64) -> bool {
    FEMALE_STRIPPER_MODELS.contains(&model_hash)
}

const OUTFIT_ITEM_COUNT_OFF: usize = 76;
const OUTFIT_ITEMS_OFF: usize = 80;
const OUTFIT_MAX_ITEMS: usize = 255;
const OWNER_SCRIPT: i32 = 6;
const INVALID_MODEL_ID: u32 = 0x3F_FFFF;
const MODEL_REQUEST_FLAGS_SCRIPT: u8 = 6;
const MODEL_REQUEST_INDEX_MASK: u16 = 0x3FFF;
const STORY_LUCIA_MODEL: u64 = 0x6B13_B6B4_3F95_9856;
const STORY_JASON_MODEL: u64 = 0xFBF1_DAE4_1545_B75D;
const LUCIA_HAIR_OWNER_NAME: u32 = 0x4C55_4349;
const JASON_OWNER_NAME: u32 = 0x4A41_534F;

const ITEM_TYPE_WEAPON: u32 = 0xE68A_4A98;
const ITEM_TYPE_COSMETIC: u32 = 0xB9B4_0A57;

// Non-removable cosmetic slots.
const SLOT_HAIR: u32 = 0x864B_03AE;
const SLOT_COLOUR: u32 = 0x83BC_550A;
const SLOT_BEARD: u32 = 0x44D2_709F;

// ---------------------------------------------------------------------------
// Native call ABI (matches GTA VI 1.0.2.1 / VISE `Gta6NativeCallCtx`)
// ---------------------------------------------------------------------------

#[repr(C)]
struct Gta6NativeCallCtx {
    args: *mut u64,
    result: *mut u64,
    arg_count: i32,
    reserved: i32,
}

#[repr(C, align(32))]
struct AlignedBuf<const N: usize>([u64; N]);

type NativeHandlerFn = unsafe extern "C" fn(*mut Gta6NativeCallCtx);

#[derive(Clone, Copy)]
struct EngineTargets {
    base: usize,
    pool_ok: bool,
    req_ok: bool,
    ct_ok: bool,
    itemdef_ok: bool,
    wear_ok: bool,
    ped_pool_ok: bool,
}

static TARGETS: OnceLock<EngineTargets> = OnceLock::new();
static ARMED: AtomicBool = AtomicBool::new(false);
static WORK_PENDING: AtomicBool = AtomicBool::new(false);
static WHEEL_ACTIVE_FLAG: AtomicBool = AtomicBool::new(false);
static IN_PERSONAL_FLAG: AtomicBool = AtomicBool::new(false);
static CATALOG_DONE: AtomicBool = AtomicBool::new(false);
static HAS_PENDING_PLAYER: AtomicBool = AtomicBool::new(false);
static NPC_HAS_WORK: AtomicBool = AtomicBool::new(false);
static NUDE_STRIPPERS_ENABLED: AtomicBool = AtomicBool::new(false);
static NPC_FAST_TICK: AtomicBool = AtomicBool::new(false);
static BASE_ADDR: AtomicUsize = AtomicUsize::new(0);
static GAME_TLS_SLOT: AtomicI32 = AtomicI32::new(-1);

unsafe fn sig_ok(base: usize, rva: usize, sig: &[u8]) -> bool {
    let ptr = (base + rva) as *const u8;
    let slice = unsafe { std::slice::from_raw_parts(ptr, sig.len()) };
    slice == sig
}

/// Verifies entry signatures and arms the Personal declothing engine for image `base`.
///
/// # Safety
/// `base` must be the mapped image base of GTA VI build `1.0.2.1`.
pub unsafe fn install(base: usize) -> Result<(), String> {
    if base == 0 {
        return Err("personal: null image base".into());
    }
    let pool_ok = unsafe {
        sig_ok(base, RVA_OUTFIT_LOOKUP, SIG_OUTFIT_LOOKUP)
            && sig_ok(base, RVA_LOCK_ENTER, SIG_LOCK_ENTER)
            && sig_ok(base, RVA_LOCK_LEAVE, SIG_LOCK_LEAVE)
    };
    let req_ok = unsafe { sig_ok(base, RVA_OUTFIT_REQUEST, SIG_OUTFIT_REQUEST) };
    let ct_ok = unsafe {
        sig_ok(base, RVA_CT_PIECE, SIG_CT_PIECE)
            && sig_ok(base, RVA_CT_ENABLE, SIG_CT_ENABLE)
            && sig_ok(base, RVA_CT_DISABLE, SIG_CT_DISABLE)
    };
    let itemdef_ok = unsafe { sig_ok(base, RVA_ITEMDEF_FIND, SIG_ITEMDEF_FIND) };
    let wear_ok = unsafe {
        sig_ok(base, RVA_ARCHETYPE_FROM_HASH, SIG_ARCHETYPE_FROM_HASH)
            && sig_ok(base, RVA_MODEL_REQUEST, SIG_MODEL_REQUEST)
            && sig_ok(base, RVA_MODEL_REQUEST_RELEASE, SIG_MODEL_REQUEST_RELEASE)
            && sig_ok(base, RVA_PED_OUTFIT_LIST, SIG_PED_OUTFIT_LIST)
            && sig_ok(base, RVA_PED_OUTFIT_ID, SIG_PED_OUTFIT_ID)
            && sig_ok(base, RVA_PED_OUTFIT_LOADED, SIG_PED_OUTFIT_LOADED)
    };
    let ped_pool_ok = is_readable_mem(base + RVA_ENTITY_TO_GUID, 8)
        && is_readable_mem(base + RVA_PED_POOL_PTR, 8);
    if !pool_ok || !req_ok {
        return Err(format!(
            "personal: outfit engine signatures mismatched (pool_ok={pool_ok}, req_ok={req_ok})"
        ));
    }
    let targets = EngineTargets { base, pool_ok, req_ok, ct_ok, itemdef_ok, wear_ok, ped_pool_ok };
    let _ = TARGETS.set(targets);
    BASE_ADDR.store(base, Ordering::Release);
    tracing::info!(
        pool_ok,
        req_ok,
        ct_ok,
        itemdef_ok,
        wear_ok,
        ped_pool_ok,
        "personal wheel: outfit declothing engine initialized"
    );
    Ok(())
}

/// Marks the Personal declothing engine armed only after the `scrThread_interp` detour succeeds.
pub fn set_armed(armed: bool) {
    ARMED.store(armed, Ordering::Release);
}

pub fn available() -> bool {
    ARMED.load(Ordering::Acquire)
}

/// Returns whether the F10 Mods `All strippers nude` toggle is currently active.
pub fn nude_strippers_enabled() -> bool {
    NUDE_STRIPPERS_ENABLED.load(Ordering::Acquire)
}

/// Enables or disables the F10 Mods `All strippers nude` live NPC stripper declothing pass.
pub fn set_nude_strippers(enabled: bool) {
    let prev = NUDE_STRIPPERS_ENABLED.swap(enabled, Ordering::AcqRel);
    if prev != enabled {
        tracing::info!(enabled, "nude strippers: F10 toggle updated");
        NPC_HAS_WORK.store(true, Ordering::Release);
        NPC_FAST_TICK.store(true, Ordering::Release);
        WORK_PENDING.store(true, Ordering::Release);
    }
}

unsafe fn call_native(base: usize, rva: usize, args: &[u64]) -> [u64; 4] {
    let mut args_buf = AlignedBuf([0u64; 32]);
    let mut res_buf = AlignedBuf([0u64; 16]);
    let n = args.len().min(32);
    args_buf.0[..n].copy_from_slice(&args[..n]);
    let mut ctx = Gta6NativeCallCtx {
        args: args_buf.0.as_mut_ptr(),
        result: res_buf.0.as_mut_ptr(),
        arg_count: n as i32,
        reserved: 0,
    };
    let handler: NativeHandlerFn = unsafe { std::mem::transmute(base + rva) };
    unsafe { handler(&mut ctx) };
    [res_buf.0[0], res_buf.0[1], res_buf.0[2], res_buf.0[3]]
}

// ---------------------------------------------------------------------------
// Outfit item & engine wrappers
// ---------------------------------------------------------------------------

#[repr(C, align(16))]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
struct PedHandle {
    lo: u64,
    hi: u64,
}

impl PedHandle {
    #[inline]
    const fn valid(self) -> bool {
        self.lo != 0 || self.hi != 0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(C)]
pub struct Item {
    pub h: u32,
    pub v: u32,
}

#[inline]
fn coll_valid(c: u32) -> bool {
    (c & 0xFFFF) != 0xFFFF
}

unsafe fn player_ped_id(t: &EngineTargets) -> PedHandle {
    let r = unsafe { call_native(t.base, NAT_PLAYER_PED_ID, &[]) };
    PedHandle { lo: r[0], hi: r[1] }
}

unsafe fn player_char_hash(t: &EngineTargets) -> u32 {
    unsafe { call_native(t.base, NAT_GET_PLAYER_CHARACTER_HASH, &[0])[0] as u32 }
}

unsafe fn entity_exists(t: &EngineTargets, ped: PedHandle) -> bool {
    ped.valid()
        && unsafe { (call_native(t.base, NAT_DOES_ENTITY_EXIST, &[ped.lo, ped.hi])[0] & 0xFF) != 0 }
}

unsafe fn is_ped_a_player(t: &EngineTargets, ped: PedHandle) -> bool {
    ped.valid()
        && unsafe { (call_native(t.base, NAT_IS_PED_A_PLAYER, &[ped.lo, ped.hi])[0] & 0xFF) != 0 }
}

unsafe fn is_ped_human(t: &EngineTargets, ped: PedHandle) -> bool {
    ped.valid()
        && unsafe { (call_native(t.base, NAT_IS_PED_HUMAN, &[ped.lo, ped.hi])[0] & 0xFF) != 0 }
}

unsafe fn is_ped_male(t: &EngineTargets, ped: PedHandle) -> bool {
    ped.valid()
        && unsafe { (call_native(t.base, NAT_IS_PED_MALE, &[ped.lo, ped.hi])[0] & 0xFF) != 0 }
}

#[repr(C)]
#[derive(Clone, Copy)]
struct RawPool {
    storage: usize,
    stride: u32,
    capacity: u32,
    used: u32,
    reserved: u32,
    pages: usize,
    free_head: u64,
    slots: usize,
    mask: u32,
    padding: u32,
}

const _: () = assert!(std::mem::size_of::<RawPool>() == 0x38);

/// Small ring-cached `VirtualQuery` readable-region checker so scanning the
/// `CPed` pool and archetype pages makes zero kernel syscalls in steady state.
#[derive(Clone, Copy)]
struct ReadableCache {
    ranges: [(usize, usize); 64],
    count: usize,
    next: usize,
}

impl Default for ReadableCache {
    fn default() -> Self {
        Self { ranges: [(0, 0); 64], count: 0, next: 0 }
    }
}

impl ReadableCache {
    #[inline]
    fn contains_cached(&self, addr: usize, end: usize) -> bool {
        for &(base, rend) in &self.ranges[..self.count] {
            if addr >= base && end <= rend {
                return true;
            }
        }
        false
    }

    #[inline]
    fn insert_range(&mut self, base: usize, end: usize) {
        if base < 0x10000 || end <= base {
            return;
        }
        self.ranges[self.next] = (base, end);
        self.next = (self.next + 1) % self.ranges.len();
        if self.count < self.ranges.len() {
            self.count += 1;
        }
    }

    #[inline]
    fn is_readable(&mut self, addr: usize, len: usize) -> bool {
        if addr < 0x10000 || len == 0 {
            return false;
        }
        let Some(end) = addr.checked_add(len) else {
            return false;
        };
        if self.contains_cached(addr, end) {
            return true;
        }
        if let Some((base, rend)) = query_readable_region(addr, len) {
            self.insert_range(base, rend);
            true
        } else {
            false
        }
    }
}

unsafe fn read_raw_ped_pool(base: usize, cache: &mut ReadableCache) -> Option<RawPool> {
    let ptr_addr = base.checked_add(RVA_PED_POOL_PTR)?;
    if !cache.is_readable(ptr_addr, std::mem::size_of::<usize>()) {
        return None;
    }
    let pool_ptr = unsafe { (ptr_addr as *const usize).read_unaligned() };
    if pool_ptr < 0x10000 || !cache.is_readable(pool_ptr, std::mem::size_of::<RawPool>()) {
        return None;
    }
    let raw = unsafe { (pool_ptr as *const RawPool).read_unaligned() };
    if raw.storage < 0x10000
        || raw.slots < 0x10000
        || raw.stride < 0x40
        || raw.stride > 0x4000
        || raw.capacity == 0
        || raw.capacity > 16384
        || raw.mask == 0
    {
        return None;
    }
    let slots_bytes = (raw.capacity as usize).checked_mul(std::mem::size_of::<u32>())?;
    if !cache.is_readable(raw.slots, slots_bytes) {
        return None;
    }
    Some(raw)
}

unsafe fn entity_to_guid(t: &EngineTargets, entity_ptr: usize) -> PedHandle {
    if !t.ped_pool_ok || entity_ptr < 0x10000 {
        return PedHandle::default();
    }
    let mut out = PedHandle::default();
    let f: unsafe extern "C" fn(usize, *mut PedHandle, i32) =
        unsafe { std::mem::transmute(t.base + RVA_ENTITY_TO_GUID) };
    unsafe { f(entity_ptr, &mut out, 2) };
    out
}

unsafe fn coll_new(t: &EngineTargets) -> u32 {
    unsafe { call_native(t.base, NAT_REQUEST_OUTFIT_COLLECTION, &[])[0] as u32 }
}

unsafe fn coll_release(t: &EngineTargets, c: u32) {
    if coll_valid(c) {
        let _ = unsafe { call_native(t.base, NAT_RELEASE_OUTFIT_COLLECTION, &[u64::from(c)]) };
    }
}

unsafe fn coll_capture(t: &EngineTargets, c: u32, ped: PedHandle) -> bool {
    unsafe {
        (call_native(
            t.base,
            NAT_COPY_PED_OUTFIT_TO_COLLECTION,
            &[ped.lo, ped.hi, u64::from(c)],
        )[0] & 0xFF)
            != 0
    }
}

unsafe fn coll_items(t: &EngineTargets, c: u32) -> Vec<Item> {
    if !t.pool_ok || !coll_valid(c) {
        return Vec::new();
    }
    let enter: unsafe extern "C" fn(usize) = unsafe { std::mem::transmute(t.base + RVA_LOCK_ENTER) };
    let leave: unsafe extern "C" fn(usize) = unsafe { std::mem::transmute(t.base + RVA_LOCK_LEAVE) };
    let lookup: unsafe extern "C" fn(u32) -> usize = unsafe { std::mem::transmute(t.base + RVA_OUTFIT_LOOKUP) };
    let lock = t.base + RVA_OUTFIT_LOCK;
    unsafe { enter(lock) };
    let entry = unsafe { lookup(c) };
    let mut out = Vec::new();
    if entry >= 0x10000 {
        let count = unsafe { ((entry + OUTFIT_ITEM_COUNT_OFF) as *const u32).read_unaligned() } as usize;
        let ptr = unsafe { ((entry + OUTFIT_ITEMS_OFF) as *const usize).read_unaligned() };
        if ptr >= 0x10000 && count > 0 {
            let n = count.min(OUTFIT_MAX_ITEMS);
            let slice = unsafe { std::slice::from_raw_parts(ptr as *const Item, n) };
            out.extend_from_slice(slice);
        }
    }
    unsafe { leave(lock) };
    out
}

unsafe fn capture_ped_outfit(t: &EngineTargets, ped: PedHandle) -> Vec<Item> {
    let c = unsafe { coll_new(t) };
    if !coll_valid(c) {
        return Vec::new();
    }
    let items = if unsafe { coll_capture(t, c, ped) } {
        unsafe { coll_items(t, c) }
    } else {
        Vec::new()
    };
    unsafe { coll_release(t, c) };
    items
}

unsafe fn ct_in_set(t: &EngineTargets, tag: u64) -> Option<bool> {
    let s = t.base + RVA_CT_SET;
    let n = unsafe { ((s + 4) as *const u32).read_unaligned() };
    if n > 4096 {
        return None;
    }
    if n == 0 {
        return Some(false);
    }
    let data = unsafe { ((s + 8) as *const usize).read_unaligned() };
    if data < 0x10000 {
        return None;
    }
    for i in 0..n as usize {
        let v = unsafe { ((data + i * 8) as *const u64).read_unaligned() };
        if v == tag {
            return Some(true);
        }
    }
    Some(false)
}

unsafe fn ct_set(t: &EngineTargets, tag: u64, enable: bool) {
    if !t.ct_ok {
        return;
    }
    let f: unsafe extern "C" fn(u64) =
        unsafe { std::mem::transmute(t.base + if enable { RVA_CT_ENABLE } else { RVA_CT_DISABLE }) };
    unsafe { f(tag) };
}

unsafe fn ct_allow_piece(t: &EngineTargets, h: u32, v: u32) {
    if !t.ct_ok {
        return;
    }
    let f: unsafe extern "C" fn(u32, u32, u32) -> usize = unsafe { std::mem::transmute(t.base + RVA_CT_PIECE) };
    let e = unsafe { f(h, v, 0) };
    if e < 0x10000 {
        return;
    }
    let tag = unsafe { ((e + 8) as *const u64).read_unaligned() };
    if tag == 0 || tag == cat::BARE_LOWER_TAG {
        return;
    }
    if unsafe { ct_in_set(t, tag) } == Some(false) {
        unsafe { ct_set(t, tag, true) };
    }
}

unsafe fn coll_insert(t: &EngineTargets, c: u32, item: Item) -> bool {
    unsafe { ct_allow_piece(t, item.h, item.v) };
    let pair = (u64::from(item.v) << 32) | u64::from(item.h);
    unsafe { (call_native(t.base, NAT_INSERT_OUTFIT_COLLECTION_ITEM, &[u64::from(c), pair])[0] & 0xFF) != 0 }
}

unsafe fn internal_request(t: &EngineTargets, c: u32) -> bool {
    if !t.req_ok {
        return false;
    }
    let done = [0u64; 4];
    let failed = [0u64; 4];
    let f: unsafe extern "C" fn(u32, i32, *const u64, *const u64) -> bool =
        unsafe { std::mem::transmute(t.base + RVA_OUTFIT_REQUEST) };
    unsafe { f(c, OWNER_SCRIPT, done.as_ptr(), failed.as_ptr()) }
}

unsafe fn coll_request_id(t: &EngineTargets, c: u32) -> (u64, u64) {
    let r = unsafe { call_native(t.base, NAT_GET_APPEARANCE_OF_OUTFIT_COLLECTION, &[u64::from(c)]) };
    (r[0], r[1] & 0xFFFF_FFFF)
}

unsafe fn request_loaded(t: &EngineTargets, id: (u64, u64)) -> bool {
    unsafe { (call_native(t.base, NAT_HAS_OUTFIT_REQUEST_LOADED, &[id.0, id.1])[0] & 0xFF) != 0 }
}

unsafe fn apply_request(t: &EngineTargets, ped: PedHandle, id: (u64, u64)) -> bool {
    unsafe {
        (call_native(
            t.base,
            NAT_APPLY_INVENTORY_ITEM_TO_PED,
            &[ped.lo, ped.hi, id.0, id.1, 0],
        )[0] & 0xFF)
            != 0
    }
}

unsafe fn coll_force_apply(t: &EngineTargets, c: u32, ped: PedHandle) -> bool {
    let ok = unsafe {
        (call_native(
            t.base,
            NAT_FORCE_APPLY_OUTFIT_AND_OV_FROM_COLL,
            &[u64::from(c), 0, ped.lo, ped.hi, 0, 0, 0],
        )[0] & 0xFF)
            != 0
    };
    if ok {
        return true;
    }
    unsafe {
        (call_native(
            t.base,
            NAT_FORCE_APPLY_OUTFIT_FROM_COLL,
            &[u64::from(c), 0, ped.lo, ped.hi, 0],
        )[0] & 0xFF)
            != 0
    }
}

unsafe fn itemdef_type(t: &EngineTargets, h: u32) -> u32 {
    if !t.itemdef_ok {
        return 0;
    }
    let reg = unsafe { ((t.base + RVA_ITEMDEF_REGISTRY) as *const usize).read_unaligned() };
    if reg < 0x10000 {
        return 0;
    }
    let find: unsafe extern "C" fn(usize, u32) -> usize = unsafe { std::mem::transmute(t.base + RVA_ITEMDEF_FIND) };
    let rec = unsafe { find(reg, h) };
    if rec < 0x10000 {
        return 0;
    }
    let ty = unsafe { ((rec + 0x10) as *const u32).read_unaligned() };
    if ty == 0 { 1 } else { ty }
}

unsafe fn is_defined_clothing(t: &EngineTargets, h: u32) -> bool {
    if h == cat::JASON_LOWER_LAYER || cat::has_u32(cat::PUBIC, h) {
        return false;
    }
    let ty = unsafe { itemdef_type(t, h) };
    ty != 0 && ty != ITEM_TYPE_WEAPON && ty != ITEM_TYPE_COSMETIC
}

// ---------------------------------------------------------------------------
// Bare-layer owner model streaming (keeps female bare layers in memory)
// ---------------------------------------------------------------------------

#[repr(C, align(16))]
#[derive(Clone, Copy, Default)]
struct IdOut {
    v: [u32; 4],
}

#[repr(C, align(16))]
#[derive(Clone, Copy, Default)]
struct Zero16([u8; 16]);

struct BnOwner {
    name: u32,
    id: u32,
    outfit: IdOut,
    word: u16,
}

unsafe fn model_id_of(t: &EngineTargets, hash: u64) -> u32 {
    let f: unsafe extern "C" fn(u64, *mut u32, u8) -> usize =
        unsafe { std::mem::transmute(t.base + RVA_ARCHETYPE_FROM_HASH) };
    let mut id = INVALID_MODEL_ID;
    let arch = unsafe { f(hash, &mut id, 0) };
    if arch == 0 || (id & INVALID_MODEL_ID) == INVALID_MODEL_ID {
        INVALID_MODEL_ID
    } else {
        id
    }
}

unsafe fn model_outfits(t: &EngineTargets, hash: u64) -> Vec<(u32, bool)> {
    let mut out = Vec::new();
    let f: unsafe extern "C" fn(u64) -> usize = unsafe { std::mem::transmute(t.base + RVA_PED_OUTFIT_LIST) };
    let list = unsafe { f(hash) };
    if list < 0x10000 {
        return out;
    }
    let n = unsafe { ((list + 4) as *const u32).read_unaligned() } as usize;
    let data = unsafe { ((list + 8) as *const usize).read_unaligned() };
    if data < 0x10000 || n == 0 || n > 1024 {
        return out;
    }
    for i in 0..n {
        let h = unsafe { ((data + i * 0x20) as *const u32).read_unaligned() };
        let pick = unsafe { ((data + i * 0x20 + 0x18) as *const u8).read_unaligned() };
        if h != 0 {
            out.push((h, pick != 0));
        }
    }
    out
}

unsafe fn model_outfit_id(t: &EngineTargets, model_id: u32, outfit: u32) -> Option<IdOut> {
    let f: unsafe extern "C" fn(*mut IdOut, u32, u32) -> usize =
        unsafe { std::mem::transmute(t.base + RVA_PED_OUTFIT_ID) };
    let mut out = IdOut::default();
    unsafe { f(&mut out, model_id, outfit) };
    (out.v[0] != 0).then_some(out)
}

unsafe fn request_model_wearing(t: &EngineTargets, model_id: u32, outfit: IdOut) -> u16 {
    let f: unsafe extern "C" fn(
        *mut u16,
        *const u32,
        *const IdOut,
        *const u32,
        u8,
        u8,
        u8,
        *const Zero16,
    ) = unsafe { std::mem::transmute(t.base + RVA_MODEL_REQUEST) };
    let mut word = 0u16;
    let zero = 0u32;
    let extra = Zero16::default();
    let mut o = outfit;
    o.v[3] = 0;
    unsafe { f(&mut word, &model_id, &o, &zero, MODEL_REQUEST_FLAGS_SCRIPT, 1, 1, &extra) };
    word
}

unsafe fn model_outfit_loaded(t: &EngineTargets, model_id: u32, outfit: IdOut) -> bool {
    if outfit.v[0] == 0 {
        return false;
    }
    let f: unsafe extern "C" fn(u32, *const IdOut, u32) -> u8 =
        unsafe { std::mem::transmute(t.base + RVA_PED_OUTFIT_LOADED) };
    let mut o = outfit;
    o.v[3] = 0;
    unsafe { f(model_id, &o, 0) != 0 }
}

// ---------------------------------------------------------------------------
// Runtime Apparel Catalog Scan (piece hash -> physical slot hash -> bucket)
// ---------------------------------------------------------------------------

struct SlotCatalog {
    item_slot: HashMap<u32, u32>,
    slot_bucket: HashMap<u32, u8>,
    ngroups: u32,
    cursor: u32,
    done: bool,
}

impl Default for SlotCatalog {
    fn default() -> Self {
        let mut slot_bucket = HashMap::new();
        // Known gap-fill slots from `modmee-ref/wear.inc` (`wd_more_places`).
        slot_bucket.insert(0x485E_E834, cat::BUCKET_OUTERWEAR); // vests
        slot_bucket.insert(0xEABE_0032, cat::BUCKET_ACCESSORIES); // gloves
        slot_bucket.insert(0xA0D2_7180, cat::BUCKET_ACCESSORIES); // backpacks
        slot_bucket.insert(0x9EE0_C21A, cat::BUCKET_ACCESSORIES); // duffels
        slot_bucket.insert(0xF8BB_65BE, cat::BUCKET_ACCESSORIES); // body armour
        slot_bucket.insert(0xCB93_90D3, cat::BUCKET_ACCESSORIES); // belt attachments
        // Essential body / hair / tattoo slots: never stripped.
        for keep_slot in [
            cat::STORY_FACE_SLOT,
            cat::STORY_HEAD_SLOT,
            cat::STORY_UPPER_SLOT,
            cat::STORY_LOWER_SLOT,
            SLOT_HAIR,
            SLOT_COLOUR,
            SLOT_BEARD,
            0xABB2_213B,
            0xFD51_EE81,
            0x6905_7228,
            0x9AB1_C4DE,
            0xF3A5_6B84,
            0x8EC4_F0AA,
            0x7892_5E45,
            0xDB28_20CB,
            0xE85F_0996,
            0x766E_F65A,
            0x9F28_E232,
            0x5969_339C,
            0x0FE6_2D1B,
            0xA34E_73FA,
            0xF969_C61B,
            0xEB40_99EE,
            0x66DF_DB06,
            0xED13_B364,
            0xF1BA_7686,
            0x1F1E_163B,
            0xFDE1_C3B3,
            0xE9E4_A2EB,
            0xC795_0F0F,
        ] {
            slot_bucket.insert(keep_slot, cat::BUCKET_COSMETIC_KEEP);
        }
        Self {
            item_slot: HashMap::new(),
            slot_bucket,
            ngroups: 0,
            cursor: 0,
            done: false,
        }
    }
}

impl SlotCatalog {
    /// Incrementally reads `COutfitManager` catalog 0 (`[base + 0x0AB566C0]`),
    /// matching `modmee-ref/wear.inc::wd_slots_tick`.
    unsafe fn scan_step(&mut self, base: usize, mut budget: u32) {
        if self.done {
            return;
        }
        let cats = unsafe { ((base + RVA_APPAREL_CATALOG) as *const usize).read_unaligned() };
        if cats < 0x10000 {
            return;
        }
        let cnt = unsafe { ((cats + 0x0C) as *const u32).read_unaligned() };
        let dense = unsafe { ((cats + 0x10) as *const usize).read_unaligned() };
        let ngroups = unsafe { ((cats + 0x18) as *const u32).read_unaligned() };
        let groups = unsafe { ((cats + 0x20) as *const usize).read_unaligned() };
        let ready = unsafe { ((cats + 0x28) as *const u8).read_unaligned() };
        if ready != 1 || dense < 0x10000 || groups < 0x10000 || ngroups == 0 || ngroups > 200_000 || cnt == 0 || cnt > 1_000_000 {
            return;
        }
        if self.ngroups != ngroups {
            self.ngroups = ngroups;
            self.cursor = 0;
        }
        while budget > 0 && self.cursor < ngroups {
            let g_ptr = (groups + self.cursor as usize * 0xD0) as *const u8;
            let g = unsafe { std::slice::from_raw_parts(g_ptr, 0xD0) };
            for k in 0..16usize {
                if g[k] >= 0x80 {
                    continue;
                }
                let off = 0x10 + k * 12;
                let h = u32::from_le_bytes([g[off], g[off + 1], g[off + 2], g[off + 3]]);
                let idx = u32::from_le_bytes([g[off + 4], g[off + 5], g[off + 6], g[off + 7]]);
                if h != 0 && idx < cnt {
                    let slot = unsafe { ((dense + idx as usize * 0x58 + 0x18) as *const u32).read_unaligned() };
                    if slot != 0 {
                        self.item_slot.insert(h, slot);
                    }
                }
            }
            budget -= 1;
            self.cursor += 1;
        }
        if self.cursor >= ngroups {
            self.done = true;
            // Seed slot -> bucket from our compiled 6,311-piece catalog using majority vote
            // so story-unique garments sharing a physical slot classify accurately.
            let mut votes: HashMap<u32, [u32; 8]> = HashMap::new();
            for &(h, bucket) in cat::WARDROBE_PIECES {
                if let Some(&slot) = self.item_slot.get(&h) {
                    if self.slot_bucket.contains_key(&slot) {
                        continue;
                    }
                    let idx = if bucket < 7 { bucket as usize } else { 7 };
                    votes.entry(slot).or_insert([0; 8])[idx] += 1;
                }
            }
            for (slot, counts) in votes {
                let (best_idx, _) = counts
                    .iter()
                    .enumerate()
                    .max_by_key(|&(_, &c)| c)
                    .unwrap_or((7, &0));
                let bucket = if best_idx < 7 { best_idx as u8 } else { cat::BUCKET_COSMETIC_KEEP };
                self.slot_bucket.insert(slot, bucket);
            }
            tracing::info!(
                pieces = self.item_slot.len(),
                slots = self.slot_bucket.len(),
                "personal wheel: apparel slot catalog ready"
            );
        }
    }

    /// Classifies an item into `Some(0..=6)` for a removable Personal slot, or `None` to keep.
    fn classify(&self, hash: u32, defined_clothing: bool) -> Option<usize> {
        // Hard keep: essential story anatomy, faces, heads, plain body parts, hair, cosmetics, bare layers.
        if cat::has_u32(cat::STORY_ESSENTIAL_ITEMS, hash)
            || cat::has_u32(cat::HEADS, hash)
            || cat::has_u32(cat::BODY_UPPER, hash)
            || cat::has_u32(cat::BODY_LOWER, hash)
            || cat::has_u32(cat::APPEAR, hash)
            || cat::has_u32(cat::PUBIC, hash)
            || cat::has_u32(cat::BARE_LAYERS, hash)
            || hash == cat::JASON_LOWER_LAYER
        {
            return None;
        }
        // Check physical slot keep-guards first.
        let phys_slot = self.item_slot.get(&hash).copied();
        if let Some(sl) = phys_slot {
            if matches!(
                sl,
                cat::STORY_FACE_SLOT
                    | cat::STORY_HEAD_SLOT
                    | cat::STORY_UPPER_SLOT
                    | cat::STORY_LOWER_SLOT
                    | SLOT_HAIR
                    | SLOT_COLOUR
                    | SLOT_BEARD
            ) {
                return None;
            }
        }
        // 1. Direct named catalog match.
        if let Some(bucket) = cat::lookup_piece_bucket(hash) {
            return (bucket < 7).then_some(bucket as usize);
        }
        // 2. Physical slot match (covers story/mission shirts, bras, pants, underwear).
        if let Some(sl) = phys_slot {
            if let Some(&bucket) = self.slot_bucket.get(&sl) {
                return (bucket < 7).then_some(bucket as usize);
            }
        }
        // 3. Fallback for remaining known clothing items.
        let known_cloth = cat::has_u32(cat::CLOTHING, hash)
            || cat::has_u32(cat::WARDROBE_ALL, hash)
            || matches!(hash, 0x016A_3A89 | 0xD4E2_C10D | 0x0800_6A1C);
        if !known_cloth && !defined_clothing {
            return None;
        }
        if cat::has_u32(cat::BOTTOMS, hash) {
            Some(cat::BUCKET_PANTS as usize)
        } else {
            Some(cat::BUCKET_SHIRT as usize)
        }
    }
}

// ---------------------------------------------------------------------------
// Engine state & command queue (script thread)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy)]
enum Command {
    Refresh,
    ToggleSlot(u8),
    StripAll,
    RestoreAll,
}

struct PendingApply {
    coll: u32,
    req_id: (u64, u64),
    ped: PedHandle,
    started: Instant,
    done_notice: String,
    fallback_tried: bool,
    applied_items: Vec<Item>,
}

/// Stable identity of a live `CPed` inside `CPed` pool (`slot_state` carries the
/// slot's generation bits, so despawn + reuse always produces a distinct key and
/// repeated `EntityToGuid` calls can never create duplicate tracking entries).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct PoolPedKey {
    slot_idx: usize,
    slot_state: u32,
}

struct TrackedStripper {
    ped_addr: usize,
    original: Vec<Item>,
    retry_after: Instant,
    next_recheck: Instant,
}

struct PendingRestore {
    key: PoolPedKey,
    ped_addr: usize,
    original: Vec<Item>,
}

struct NpcPendingApply {
    coll: u32,
    req_id: (u64, u64),
    key: PoolPedKey,
    ped_addr: usize,
    ped: PedHandle,
    model: u64,
    is_restore: bool,
    started: Instant,
    fallback_tried: bool,
    original_if_strip: Option<Vec<Item>>,
    stripped_count: usize,
    has_bare_upper: bool,
    has_bare_lower: bool,
}

struct NpcStripperState {
    active_last_tick: bool,
    tracked: HashMap<PoolPedKey, TrackedStripper>,
    restore_queue: VecDeque<PendingRestore>,
    pending: Option<NpcPendingApply>,
    last_scan: Instant,
    next_scan_gap: Duration,
    logged_models: HashSet<u64>,
    /// Cooldown for strippers that failed first strip or had nothing removable,
    /// avoiding repeated native calls every scan tick.
    skip_until: HashMap<PoolPedKey, Instant>,
    region_cache: ReadableCache,
    restore_ok: usize,
    restore_fail: usize,
}

impl Default for NpcStripperState {
    fn default() -> Self {
        let past = Instant::now() - Duration::from_secs(10);
        Self {
            active_last_tick: false,
            tracked: HashMap::new(),
            restore_queue: VecDeque::new(),
            pending: None,
            last_scan: past,
            next_scan_gap: Duration::from_millis(100),
            logged_models: HashSet::new(),
            skip_until: HashMap::new(),
            region_cache: ReadableCache::default(),
            restore_ok: 0,
            restore_fail: 0,
        }
    }
}

impl NpcStripperState {
    fn has_work(&self) -> bool {
        self.active_last_tick
            || self.pending.is_some()
            || !self.restore_queue.is_empty()
            || !self.tracked.is_empty()
    }

    fn needs_fast_tick(&self) -> bool {
        self.pending.is_some()
            || !self.restore_queue.is_empty()
            || self.next_scan_gap <= Duration::from_millis(200)
    }

    /// Moves all tracked strippers into the restore queue on `ON -> OFF` without duplicates.
    fn enqueue_all_restores(&mut self) -> usize {
        let drained: Vec<(PoolPedKey, TrackedStripper)> = self.tracked.drain().collect();
        let mut added = 0usize;
        for (key, entry) in drained {
            if entry.original.is_empty() {
                continue;
            }
            if !self.restore_queue.iter().any(|r| r.key == key) {
                self.restore_queue.push_back(PendingRestore {
                    key,
                    ped_addr: entry.ped_addr,
                    original: entry.original,
                });
                added += 1;
            }
        }
        self.restore_ok = 0;
        self.restore_fail = 0;
        added
    }

    /// On rapid `OFF -> ON` before all restores finished, returns un-restored entries
    /// back into `tracked` so their true original clothed outfits are never lost.
    fn reclaim_pending_restores(&mut self, now: Instant) {
        while let Some(r) = self.restore_queue.pop_front() {
            self.tracked.entry(r.key).or_insert(TrackedStripper {
                ped_addr: r.ped_addr,
                original: r.original,
                retry_after: now,
                next_recheck: now,
            });
        }
    }
}

/// Builds a 100%-nude adult female stripper outfit from `worn`, removing every
/// clothing bucket (0..=6) while preserving head, face, hair, body parts, and
/// cosmetics, and attaching optional skin-tone-matched bare upper & lower layers.
/// Returns `None` if `worn` is empty, contains any child wardrobe item, leaves
/// no essential body parts, or requires no change.
fn build_female_stripper_bare_outfit(
    catalog: &SlotCatalog,
    worn: &[Item],
    mut is_def_clothing: impl FnMut(u32) -> bool,
    bare_upper: Option<u32>,
    bare_lower: Option<u32>,
) -> Option<(Vec<Item>, usize, bool, bool)> {
    if worn.is_empty() || EngineState::contains_child_item(worn) {
        return None;
    }
    let mut kept = Vec::with_capacity(worn.len() + 2);
    let mut stripped = 0usize;
    for &it in worn {
        let def = is_def_clothing(it.h);
        if catalog.classify(it.h, def).is_some() {
            stripped += 1;
        } else {
            kept.push(it);
        }
    }
    if kept.is_empty() {
        return None;
    }
    let mut added_any_bare = false;
    if let Some(u) = bare_upper {
        if !kept.iter().any(|i| i.h == u || cat::is_female_bare_upper(i.h)) {
            kept.push(Item { h: u, v: cat::PLAIN_VARIANT });
            added_any_bare = true;
        }
    }
    if let Some(l) = bare_lower {
        if !kept.iter().any(|i| i.h == l || cat::is_female_bare_lower(i.h)) {
            kept.push(Item { h: l, v: cat::PLAIN_VARIANT });
            added_any_bare = true;
        }
    }
    if stripped == 0 && !added_any_bare {
        return None;
    }
    let has_upper = kept.iter().any(|i| cat::is_female_bare_upper(i.h));
    let has_lower = kept.iter().any(|i| cat::is_female_bare_lower(i.h));
    Some((kept, stripped, has_upper, has_lower))
}

struct EngineState {
    catalog: SlotCatalog,
    ped: PedHandle,
    char_hash: u32,
    worn: Vec<Item>,
    worn_by_slot: [Vec<Item>; 7],
    removed_by_slot: [Vec<Item>; 7],
    added_bare_upper: Option<Item>,
    added_bare_lower: Option<Item>,
    /// True only if we transitioned `BARE_LOWER_TAG` from false -> true (never turn off a
    /// game-owned shower/cutscene tag).
    lower_tag_was_ours: bool,
    player_needs_lower_tag: bool,
    npc_needs_lower_tag: bool,
    owners: Vec<BnOwner>,
    owners_state: i8, // 0 = not requested, 1 = requested, -1 = unavailable
    pending: Option<PendingApply>,
    notice: String,
    notice_until: Option<Instant>,
    last_refresh: Instant,
    /// Suppresses stale-capture `removed_by_slot` pruning briefly after an outfit apply,
    /// since `COPY_PED_OUTFIT_TO_COLLECTION` can lag 1-2 frames behind `APPLY_INVENTORY_ITEM_TO_PED`.
    suppress_prune_until: Instant,
    npc_strippers: NpcStripperState,
}

impl Default for EngineState {
    fn default() -> Self {
        let past = Instant::now() - Duration::from_secs(10);
        Self {
            catalog: SlotCatalog::default(),
            ped: PedHandle::default(),
            char_hash: 0,
            worn: Vec::new(),
            worn_by_slot: std::array::from_fn(|_| Vec::new()),
            removed_by_slot: std::array::from_fn(|_| Vec::new()),
            added_bare_upper: None,
            added_bare_lower: None,
            lower_tag_was_ours: false,
            player_needs_lower_tag: false,
            npc_needs_lower_tag: false,
            owners: Vec::new(),
            owners_state: 0,
            pending: None,
            notice: String::new(),
            notice_until: None,
            last_refresh: past,
            suppress_prune_until: past,
            npc_strippers: NpcStripperState::default(),
        }
    }
}

static COMMANDS: LazyLock<Mutex<VecDeque<Command>>> = LazyLock::new(Mutex::default);
static ENGINE: LazyLock<Mutex<EngineState>> = LazyLock::new(Mutex::default);

fn queue_command(cmd: Command) {
    let mut q = COMMANDS.lock().unwrap_or_else(|e| e.into_inner());
    q.push_back(cmd);
    WORK_PENDING.store(true, Ordering::Release);
}

impl EngineState {
    unsafe fn sync_lower_tag(&mut self, t: &EngineTargets) {
        let want = self.player_needs_lower_tag || self.npc_needs_lower_tag;
        if want {
            if !self.lower_tag_was_ours && unsafe { ct_in_set(t, cat::BARE_LOWER_TAG) } == Some(false) {
                unsafe { ct_set(t, cat::BARE_LOWER_TAG, true) };
                self.lower_tag_was_ours = true;
            }
        } else if self.lower_tag_was_ours {
            unsafe { ct_set(t, cat::BARE_LOWER_TAG, false) };
            self.lower_tag_was_ours = false;
        }
    }

    fn reset_for_new_ped(&mut self, t: &EngineTargets, ped: PedHandle, char_hash: u32) {
        if let Some(p) = self.pending.take() {
            unsafe { coll_release(t, p.coll) };
        }
        self.player_needs_lower_tag = false;
        unsafe { self.sync_lower_tag(t) };
        self.ped = ped;
        self.char_hash = char_hash;
        self.worn.clear();
        for v in &mut self.worn_by_slot {
            v.clear();
        }
        for v in &mut self.removed_by_slot {
            v.clear();
        }
        self.added_bare_upper = None;
        self.added_bare_lower = None;
    }

    fn set_notice(&mut self, msg: impl Into<String>) {
        self.notice = msg.into();
        self.notice_until = Some(Instant::now() + Duration::from_secs(3));
    }

    fn active_notice(&self) -> String {
        if let Some(until) = self.notice_until {
            if Instant::now() < until {
                return self.notice.clone();
            }
        }
        String::new()
    }

    fn rebuild_worn_buckets(&mut self, t: Option<&EngineTargets>, items: Vec<Item>, allow_prune_removed: bool) {
        self.worn = items;
        for v in &mut self.worn_by_slot {
            v.clear();
        }
        for &it in &self.worn {
            let def = t.is_some_and(|targets| unsafe { is_defined_clothing(targets, it.h) });
            if let Some(slot) = self.catalog.classify(it.h, def) {
                self.worn_by_slot[slot].push(it);
                if allow_prune_removed {
                    // Only clear a saved garment once the settle window has passed and
                    // the game genuinely re-equipped it (e.g., via wardrobe/shop).
                    self.removed_by_slot[slot].retain(|r| r.h != it.h);
                }
            }
        }
        self.last_refresh = Instant::now();
    }

    unsafe fn refresh_worn(&mut self, t: &EngineTargets, ped: PedHandle) {
        let now = Instant::now();
        if now < self.suppress_prune_until {
            // Let the ped's freshly applied outfit settle before overwriting our optimistic
            // `worn` state with a potentially 1-frame-stale capture from the game.
            return;
        }
        let items = unsafe { capture_ped_outfit(t, ped) };
        if items.is_empty() {
            return;
        }
        let first_for_ped = self.worn.is_empty();
        self.rebuild_worn_buckets(Some(t), items, true);
        if first_for_ped {
            let counts: [usize; 7] = std::array::from_fn(|i| self.worn_by_slot[i].len());
            tracing::info!(
                ped_lo = format_args!("{:#018x}", ped.lo),
                ped_hi = format_args!("{:#018x}", ped.hi),
                char_hash = format_args!("{:#010x}", self.char_hash),
                total_items = self.worn.len(),
                ?counts,
                "personal wheel: captured initial ped outfit"
            );
        }
    }

    unsafe fn ensure_bare_owners(&mut self, t: &EngineTargets) {
        if self.owners_state != 0 {
            return;
        }
        self.owners_state = -1;
        if !t.wear_ok {
            return;
        }
        let mut wanted_names: Vec<u32> = Vec::new();
        for &(_, owner_name) in cat::BARE_OWNERS {
            if !wanted_names.contains(&owner_name) {
                wanted_names.push(owner_name);
            }
        }
        let map = t.base + RVA_ARCHETYPE_MAP;
        let buckets = unsafe { ((map + 4) as *const u32).read_unaligned() };
        if buckets == 0 || buckets > (1 << 20) {
            return;
        }
        let lookup: unsafe extern "C" fn(u64, *mut u32, u8) -> usize =
            unsafe { std::mem::transmute(t.base + RVA_ARCHETYPE_FROM_HASH) };
        for b in 0..buckets as usize {
            if self.owners.len() >= wanted_names.len() {
                break;
            }
            let bucket = map + 8 + 0x58 * b;
            let n = unsafe { ((bucket + 4) as *const u32).read_unaligned() };
            let keys = unsafe { ((bucket + 8) as *const usize).read_unaligned() };
            if n == 0 || n > (1 << 16) || keys < 0x10000 {
                continue;
            }
            for k in 0..n as usize {
                if self.owners.len() >= wanted_names.len() {
                    break;
                }
                let hash = unsafe { ((keys + 8 * k) as *const u64).read_unaligned() };
                if hash == 0 {
                    continue;
                }
                let mut id = INVALID_MODEL_ID;
                let arch = unsafe { lookup(hash, &mut id, 0) };
                if arch < 0x10000 || (id & INVALID_MODEL_ID) == INVALID_MODEL_ID {
                    continue;
                }
                let kind = unsafe { ((arch + 153) as *const u8).read_unaligned() };
                if (kind & 7) != 6 {
                    continue;
                }
                let outfits = unsafe { model_outfits(t, hash) };
                if outfits.is_empty() {
                    continue;
                }
                let want = outfits.iter().find(|o| o.1).unwrap_or(&outfits[0]).0;
                let Some(oid) = (unsafe { model_outfit_id(t, id, want) }) else { continue };
                let name = oid.v[1];
                if !wanted_names.contains(&name) || self.owners.iter().any(|o| o.name == name) {
                    continue;
                }
                self.owners.push(BnOwner { name, id, outfit: oid, word: 0 });
            }
        }
        for (model_hash, name) in [
            (STORY_LUCIA_MODEL, LUCIA_HAIR_OWNER_NAME),
            (STORY_JASON_MODEL, JASON_OWNER_NAME),
        ] {
            let id = unsafe { model_id_of(t, model_hash) };
            if id != INVALID_MODEL_ID {
                for (of, _) in unsafe { model_outfits(t, model_hash) } {
                    if let Some(oid) = unsafe { model_outfit_id(t, id, of) } {
                        self.owners.push(BnOwner { name, id, outfit: oid, word: 0 });
                        break;
                    }
                }
            }
        }
        for o in &mut self.owners {
            let w = unsafe { request_model_wearing(t, o.id, o.outfit) };
            o.word = if (w & MODEL_REQUEST_INDEX_MASK) != 0 { w } else { 0 };
        }
        if !self.owners.is_empty() {
            self.owners_state = 1;
            tracing::info!(owners = self.owners.len(), "personal wheel: requested bare layer owner models");
        }
    }

    unsafe fn layer_ready(&self, t: &EngineTargets, layer: u32) -> bool {
        for &(l, owner_name) in cat::BARE_OWNERS {
            if l == layer {
                for o in &self.owners {
                    if o.name == owner_name && o.word != 0 && unsafe { model_outfit_loaded(t, o.id, o.outfit) } {
                        return true;
                    }
                }
            }
        }
        false
    }

    unsafe fn pick_female_bare(
        &self,
        t: &EngineTargets,
        items: &[Item],
        upper: bool,
        allow_midtone_fallback: bool,
    ) -> Option<u32> {
        // Already wearing a bare layer for this zone?
        for it in items {
            if (upper && cat::is_female_bare_upper(it.h)) || (!upper && cat::is_female_bare_lower(it.h)) {
                return None;
            }
        }
        let body_table = if upper { cat::BODY_UPPER } else { cat::BODY_LOWER };
        let mut first_part = 0u32;
        for it in items {
            if !cat::has_u32(body_table, it.h) {
                continue;
            }
            if first_part == 0 {
                first_part = it.h;
            }
            for &(part, layer) in cat::BARE_MATCH {
                if part == it.h
                    && ((upper && cat::is_female_bare_upper(layer)) || (!upper && cat::is_female_bare_lower(layer)))
                    && unsafe { self.layer_ready(t, layer) }
                {
                    return Some(layer);
                }
            }
        }
        if first_part != 0 {
            for &(part, layer) in cat::BARE_NEAREST {
                if part == first_part
                    && ((upper && cat::is_female_bare_upper(layer)) || (!upper && cat::is_female_bare_lower(layer)))
                    && unsafe { self.layer_ready(t, layer) }
                {
                    return Some(layer);
                }
            }
            // Fallback even if owner readiness check lags (e.g., story Lucia layers already resident).
            for &(part, layer) in cat::BARE_NEAREST {
                if part == first_part
                    && ((upper && cat::is_female_bare_upper(layer)) || (!upper && cat::is_female_bare_lower(layer)))
                {
                    return Some(layer);
                }
            }
        }
        if allow_midtone_fallback {
            // Mid-tone defaults owned by common female owner models (matches `bare.inc:475`).
            let preferred = if upper { 0x768F_20FB } else { 0x2DD2_4E78 };
            if unsafe { self.layer_ready(t, preferred) } {
                return Some(preferred);
            }
            if upper {
                for &layer in cat::FEMALE_BARE_UPPER {
                    if unsafe { self.layer_ready(t, layer) } {
                        return Some(layer);
                    }
                }
            } else {
                for &layer in cat::BARE_LAYERS {
                    if cat::is_female_bare_lower(layer) && unsafe { self.layer_ready(t, layer) } {
                        return Some(layer);
                    }
                }
            }
        }
        None
    }

    fn has_female_body(items: &[Item], upper: bool) -> bool {
        let table = if upper { cat::BODY_UPPER } else { cat::BODY_LOWER };
        let lucia_part = if upper { 0x492E_EE75 } else { 0x07D2_7AF3 };
        items.iter().any(|it| it.h == lucia_part || cat::has_u32(table, it.h))
    }

    unsafe fn submit_outfit(&mut self, t: &EngineTargets, ped: PedHandle, items: Vec<Item>, done_notice: String) -> bool {
        if let Some(old) = self.pending.take() {
            unsafe { coll_release(t, old.coll) };
        }
        // Enable lower content tag if any female lower bare layer is in the outgoing outfit.
        self.player_needs_lower_tag = items.iter().any(|i| cat::is_female_bare_lower(i.h));
        unsafe { self.sync_lower_tag(t) };

        let coll = unsafe { coll_new(t) };
        if !coll_valid(coll) {
            tracing::warn!(ped_lo = format_args!("{:#018x}", ped.lo), "personal wheel: coll_new returned invalid slot");
            self.set_notice("NO FREE OUTFIT SLOT - TRY AGAIN");
            return false;
        }
        let mut inserted = 0usize;
        let mut refused = 0usize;
        for &it in &items {
            if unsafe { coll_insert(t, coll, it) } {
                inserted += 1;
            } else {
                refused += 1;
            }
        }
        if inserted == 0 {
            unsafe { coll_release(t, coll) };
            tracing::warn!(ped_lo = format_args!("{:#018x}", ped.lo), total = items.len(), "personal wheel: all outfit items refused");
            self.set_notice("OUTFIT REJECTED BY ENGINE");
            return false;
        }
        if !unsafe { internal_request(t, coll) } {
            // Try immediate force-apply fallback.
            let ok = unsafe { coll_force_apply(t, coll, ped) };
            unsafe { coll_release(t, coll) };
            tracing::info!(ped_lo = format_args!("{:#018x}", ped.lo), inserted, refused, ok, notice = %done_notice, "personal wheel: outfit force-apply fallback");
            if ok {
                self.set_notice(done_notice);
                self.suppress_prune_until = Instant::now() + Duration::from_millis(650);
                self.rebuild_worn_buckets(Some(t), items, false);
                return true;
            }
            self.set_notice("FAILED TO APPLY OUTFIT");
            return false;
        }
        let req_id = unsafe { coll_request_id(t, coll) };
        tracing::info!(ped_lo = format_args!("{:#018x}", ped.lo), inserted, refused, coll, notice = %done_notice, "personal wheel: outfit request submitted");
        self.pending = Some(PendingApply {
            coll,
            req_id,
            ped,
            started: Instant::now(),
            done_notice,
            fallback_tried: false,
            applied_items: items,
        });
        true
    }

    unsafe fn apply_bare_layers_for_target(&mut self, t: &EngineTargets, target: &mut Vec<Item>) {
        let mut has_upper_cloth = false;
        let mut has_lower_cloth = false;
        for &it in target.iter() {
            let def = unsafe { is_defined_clothing(t, it.h) };
            if let Some(slot) = self.catalog.classify(it.h, def) {
                match slot {
                    0 | 1 | 2 => has_upper_cloth = true,
                    5 | 6 => has_lower_cloth = true,
                    _ => {}
                }
            }
        }

        if has_upper_cloth {
            if let Some(added) = self.added_bare_upper.take() {
                target.retain(|i| i.h != added.h);
            }
        } else if Self::has_female_body(target, true) {
            unsafe { self.ensure_bare_owners(t) };
            if let Some(layer) = unsafe { self.pick_female_bare(t, target, true, false) } {
                let item = Item { h: layer, v: cat::PLAIN_VARIANT };
                if !target.iter().any(|i| i.h == item.h) {
                    target.push(item);
                    self.added_bare_upper = Some(item);
                }
            }
        }

        if has_lower_cloth {
            if let Some(added) = self.added_bare_lower.take() {
                target.retain(|i| i.h != added.h);
            }
        } else if Self::has_female_body(target, false) {
            unsafe { self.ensure_bare_owners(t) };
            if let Some(layer) = unsafe { self.pick_female_bare(t, target, false, false) } {
                let item = Item { h: layer, v: cat::PLAIN_VARIANT };
                if !target.iter().any(|i| i.h == item.h) {
                    target.push(item);
                    self.added_bare_lower = Some(item);
                }
            }
            if self.char_hash == cat::PERSCHAR_LUCIA
                && !target.iter().any(|i| cat::has_u32(cat::PUBIC, i.h))
            {
                target.push(Item { h: cat::LUCIA_PUBIC_HAIR, v: cat::PLAIN_VARIANT });
            }
        } else if (self.char_hash == cat::PERSCHAR_JASON || target.iter().any(|i| i.h == 0x2578_9079))
            && !target.iter().any(|i| i.h == cat::JASON_LOWER_LAYER)
        {
            target.push(Item { h: cat::JASON_LOWER_LAYER, v: cat::JASON_LOWER_VARIANT });
        }
    }

    fn contains_child_item(items: &[Item]) -> bool {
        items.iter().any(|i| cat::has_u32(cat::CHILD_ITEMS, i.h))
    }

    unsafe fn exec_toggle_slot(&mut self, t: &EngineTargets, ped: PedHandle, slot_idx: u8) {
        if slot_idx == SlotKind::All as u8 {
            let any_worn = self.worn_by_slot.iter().any(|v| !v.is_empty());
            if any_worn {
                unsafe { self.exec_strip_all(t, ped) };
            } else {
                unsafe { self.exec_restore_all(t, ped) };
            }
            return;
        }
        let s = slot_idx as usize;
        if s >= 7 {
            return;
        }
        unsafe { self.refresh_worn(t, ped) };
        if self.worn.is_empty() || Self::contains_child_item(&self.worn) {
            self.set_notice("UNAVAILABLE FOR THIS CHARACTER");
            return;
        }

        let label = SlotKind::from_index(slot_idx).map_or("ITEM", SlotKind::short_label);
        let mut target = self.worn.clone();
        if !self.worn_by_slot[s].is_empty() {
            // Take off all pieces in this slot and save them for restore once submitted.
            let to_remove = self.worn_by_slot[s].clone();
            target.retain(|it| !to_remove.iter().any(|r| r.h == it.h));
            unsafe { self.apply_bare_layers_for_target(t, &mut target) };
            if unsafe { self.submit_outfit(t, ped, target, format!("{label} REMOVED")) } {
                for &it in &to_remove {
                    if !self.removed_by_slot[s].iter().any(|r| r.h == it.h) {
                        self.removed_by_slot[s].push(it);
                    }
                }
            }
        } else if !self.removed_by_slot[s].is_empty() {
            // Put saved pieces for this slot back on (only clear saved slot if submission succeeds).
            let to_restore = self.removed_by_slot[s].clone();
            for &it in &to_restore {
                if !target.iter().any(|w| w.h == it.h) {
                    target.push(it);
                }
            }
            unsafe { self.apply_bare_layers_for_target(t, &mut target) };
            if unsafe { self.submit_outfit(t, ped, target, format!("{label} RESTORED")) } {
                self.removed_by_slot[s].clear();
            }
        } else {
            self.set_notice(format!("NO {label} TO TOGGLE"));
        }
    }

    unsafe fn exec_strip_all(&mut self, t: &EngineTargets, ped: PedHandle) {
        unsafe { self.refresh_worn(t, ped) };
        if self.worn.is_empty() || Self::contains_child_item(&self.worn) {
            self.set_notice("UNAVAILABLE FOR THIS CHARACTER");
            return;
        }
        let mut stripped: Vec<(usize, Item)> = Vec::new();
        let mut target = Vec::with_capacity(self.worn.len());
        for &it in &self.worn {
            let def = unsafe { is_defined_clothing(t, it.h) };
            if let Some(slot) = self.catalog.classify(it.h, def) {
                stripped.push((slot, it));
            } else {
                target.push(it);
            }
        }
        if stripped.is_empty() {
            self.set_notice("ALREADY UNDRESSED");
            return;
        }
        unsafe { self.apply_bare_layers_for_target(t, &mut target) };
        if unsafe { self.submit_outfit(t, ped, target, "ALL CLOTHES REMOVED".into()) } {
            for (slot, it) in stripped {
                if !self.removed_by_slot[slot].iter().any(|r| r.h == it.h) {
                    self.removed_by_slot[slot].push(it);
                }
            }
        }
    }

    unsafe fn exec_restore_all(&mut self, t: &EngineTargets, ped: PedHandle) {
        unsafe { self.refresh_worn(t, ped) };
        if self.worn.is_empty() || Self::contains_child_item(&self.worn) {
            self.set_notice("UNAVAILABLE FOR THIS CHARACTER");
            return;
        }
        let mut target = self.worn.clone();
        let mut restored = 0usize;
        for slot_saved in &self.removed_by_slot {
            for &it in slot_saved {
                if !target.iter().any(|w| w.h == it.h) {
                    target.push(it);
                    restored += 1;
                }
            }
        }
        if restored == 0 {
            tracing::info!("personal wheel: restore_all skipped (no saved removed items)");
            self.set_notice("NOTHING TO RESTORE");
            return;
        }
        unsafe { self.apply_bare_layers_for_target(t, &mut target) };
        if unsafe { self.submit_outfit(t, ped, target, "ALL CLOTHES RESTORED".into()) } {
            for slot_saved in &mut self.removed_by_slot {
                slot_saved.clear();
            }
        }
    }

    fn build_slots_snapshot(&self) -> [SlotSnapshot; 8] {
        let mut total_worn = 0u8;
        let mut total_removed = 0u8;
        let mut slots = SlotKind::ALL.map(SlotSnapshot::empty);
        for i in 0..7usize {
            let w = self.worn_by_slot[i].len().min(99) as u8;
            let r = self.removed_by_slot[i].len().min(99) as u8;
            total_worn = total_worn.saturating_add(w);
            total_removed = total_removed.saturating_add(r);
            slots[i].status = if w > 0 {
                SlotStatus::Worn
            } else if r > 0 {
                SlotStatus::Removed
            } else {
                SlotStatus::Empty
            };
            slots[i].count = if w > 0 { w } else { r };
        }
        slots[7].status = if total_worn > 0 {
            SlotStatus::Worn
        } else if total_removed > 0 {
            SlotStatus::Removed
        } else {
            SlotStatus::Empty
        };
        slots[7].count = if total_worn > 0 { total_worn } else { total_removed };
        slots[7].detail = if total_worn > 0 {
            format!("STRIP ALL ({total_worn} WORN)")
        } else if total_removed > 0 {
            format!("RESTORE ALL ({total_removed} REMOVED)")
        } else {
            "NO CLOTHING DETECTED".into()
        };
        slots
    }

    /// Submits a single async outfit request for an NPC stripper (either stripping 100% bare
    /// or restoring her saved original outfit). Always keeps at most 1 NPC outfit collection
    /// live at a time so `g_OutfitCollectionPool` is never exhausted.
    #[allow(clippy::too_many_arguments)]
    unsafe fn submit_npc_outfit(
        &mut self,
        t: &EngineTargets,
        key: PoolPedKey,
        ped_addr: usize,
        ped: PedHandle,
        model: u64,
        items: &[Item],
        is_restore: bool,
        original_if_strip: Option<Vec<Item>>,
        stripped_count: usize,
        has_bare_upper: bool,
        has_bare_lower: bool,
    ) -> bool {
        if let Some(old) = self.npc_strippers.pending.take() {
            unsafe { coll_release(t, old.coll) };
        }
        if !is_restore && has_bare_lower && !self.npc_needs_lower_tag {
            self.npc_needs_lower_tag = true;
            unsafe { self.sync_lower_tag(t) };
        }
        let coll = unsafe { coll_new(t) };
        if !coll_valid(coll) {
            return false;
        }
        let mut inserted = 0usize;
        for &it in items {
            if unsafe { coll_insert(t, coll, it) } {
                inserted += 1;
            }
        }
        if inserted == 0 {
            unsafe { coll_release(t, coll) };
            return false;
        }
        if !unsafe { internal_request(t, coll) } {
            let ok = unsafe { coll_force_apply(t, coll, ped) };
            unsafe { coll_release(t, coll) };
            if !is_restore && ok {
                let now = Instant::now();
                let recheck = if has_bare_upper && has_bare_lower {
                    Duration::from_secs(10)
                } else {
                    Duration::from_secs(2)
                };
                if let Some(orig) = original_if_strip {
                    self.npc_strippers.tracked.insert(
                        key,
                        TrackedStripper {
                            ped_addr,
                            original: orig,
                            retry_after: now,
                            next_recheck: now + recheck,
                        },
                    );
                } else if let Some(entry) = self.npc_strippers.tracked.get_mut(&key) {
                    entry.next_recheck = now + recheck;
                }
            } else if is_restore {
                if ok {
                    self.npc_strippers.restore_ok += 1;
                } else {
                    self.npc_strippers.restore_fail += 1;
                }
            }
            return ok;
        }
        let req_id = unsafe { coll_request_id(t, coll) };
        self.npc_strippers.pending = Some(NpcPendingApply {
            coll,
            req_id,
            key,
            ped_addr,
            ped,
            model,
            is_restore,
            started: Instant::now(),
            fallback_tried: false,
            original_if_strip,
            stripped_count,
            has_bare_upper,
            has_bare_lower,
        });
        true
    }

    /// Runs on the script thread to strip all live adult female strippers 100% nude while the
    /// F10 Mods `All strippers nude` toggle is ON, and cleanly restores their saved outfits
    /// when toggled OFF.
    unsafe fn tick_nude_strippers(&mut self, t: &EngineTargets, player_ped: PedHandle, now: Instant) {
        let enabled = NUDE_STRIPPERS_ENABLED.load(Ordering::Acquire);

        // Handle ON -> OFF transition: release bare-lower tag before restoring (matching Personal
        // Restore All), cancel any in-flight strip, and enqueue deduplicated restores.
        if !enabled && self.npc_strippers.active_last_tick {
            self.npc_strippers.active_last_tick = false;
            if let Some(p) = self.npc_strippers.pending.as_ref() {
                if !p.is_restore {
                    let p = self.npc_strippers.pending.take().unwrap();
                    unsafe { coll_release(t, p.coll) };
                }
            }
            self.npc_needs_lower_tag = false;
            unsafe { self.sync_lower_tag(t) };
            self.npc_strippers.skip_until.clear();
            let count = self.npc_strippers.enqueue_all_restores();
            tracing::info!(queued_restores = count, "nude strippers: disabled, restoring tracked strippers");
        } else if enabled && !self.npc_strippers.active_last_tick {
            self.npc_strippers.active_last_tick = true;
            // Preserve true original clothed outfits if the user toggled back ON mid-restore.
            self.npc_strippers.reclaim_pending_restores(now);
            self.npc_strippers.last_scan = now - Duration::from_secs(10);
            self.npc_strippers.next_scan_gap = Duration::from_millis(80);
            tracing::info!("nude strippers: enabled (female strippers only, 100% nude)");
        }

        // 1. Poll any in-flight NPC outfit apply (strip or restore).
        if let Some(p) = self.npc_strippers.pending.as_mut() {
            if !unsafe { entity_exists(t, p.ped) } {
                let p = self.npc_strippers.pending.take().unwrap();
                unsafe { coll_release(t, p.coll) };
            } else {
                let loaded = unsafe { request_loaded(t, p.req_id) };
                let elapsed = now.duration_since(p.started);
                let fallback_ms = if p.is_restore { 250 } else { 800 };
                let finish_strip = |st: &mut NpcStripperState, p: NpcPendingApply, ok: bool| {
                    if ok {
                        let recheck = if p.has_bare_upper && p.has_bare_lower {
                            Duration::from_secs(10)
                        } else {
                            Duration::from_secs(2)
                        };
                        if let Some(orig) = p.original_if_strip {
                            st.tracked.insert(
                                p.key,
                                TrackedStripper {
                                    ped_addr: p.ped_addr,
                                    original: orig,
                                    retry_after: now,
                                    next_recheck: now + recheck,
                                },
                            );
                        } else if let Some(entry) = st.tracked.get_mut(&p.key) {
                            entry.next_recheck = now + recheck;
                        }
                        if st.logged_models.insert(p.model) {
                            tracing::info!(
                                model = format_args!("{:#018x}", p.model),
                                stripped = p.stripped_count,
                                bare_upper = p.has_bare_upper,
                                bare_lower = p.has_bare_lower,
                                "nude strippers: stripped female dancer 100% nude"
                            );
                        }
                    } else if let Some(entry) = st.tracked.get_mut(&p.key) {
                        entry.retry_after = now + Duration::from_secs(4);
                    } else {
                        st.skip_until.insert(p.key, now + Duration::from_secs(6));
                    }
                };
                if loaded {
                    let p = self.npc_strippers.pending.take().unwrap();
                    let ok = unsafe { apply_request(t, p.ped, p.req_id) }
                        || unsafe { coll_force_apply(t, p.coll, p.ped) };
                    unsafe { coll_release(t, p.coll) };
                    if p.is_restore {
                        if ok {
                            self.npc_strippers.restore_ok += 1;
                        } else {
                            self.npc_strippers.restore_fail += 1;
                        }
                    } else {
                        finish_strip(&mut self.npc_strippers, p, ok);
                    }
                } else if elapsed > Duration::from_millis(fallback_ms) && !p.fallback_tried {
                    p.fallback_tried = true;
                    let coll = p.coll;
                    let ped = p.ped;
                    if unsafe { coll_force_apply(t, coll, ped) } {
                        let p = self.npc_strippers.pending.take().unwrap();
                        unsafe { coll_release(t, p.coll) };
                        if p.is_restore {
                            self.npc_strippers.restore_ok += 1;
                        } else {
                            finish_strip(&mut self.npc_strippers, p, true);
                        }
                    }
                } else if elapsed > Duration::from_secs(2) {
                    let p = self.npc_strippers.pending.take().unwrap();
                    unsafe { coll_release(t, p.coll) };
                    if p.is_restore {
                        self.npc_strippers.restore_fail += 1;
                    } else {
                        finish_strip(&mut self.npc_strippers, p, false);
                    }
                }
            }
        }

        // Yield to player's own Personal wheel apply or an active NPC apply.
        if self.pending.is_some() || self.npc_strippers.pending.is_some() {
            return;
        }

        // 2. If disabled, drain restore queue 1 ped at a time using live pool validation.
        if !enabled {
            if !self.npc_strippers.restore_queue.is_empty() {
                let raw_opt = unsafe { read_raw_ped_pool(t.base, &mut self.npc_strippers.region_cache) };
                while let Some(r) = self.npc_strippers.restore_queue.pop_front() {
                    let still_same_ped = raw_opt.is_some_and(|raw| {
                        let slots = unsafe {
                            std::slice::from_raw_parts(raw.slots as *const u32, raw.capacity as usize)
                        };
                        slots.get(r.key.slot_idx).copied() == Some(r.key.slot_state)
                    });
                    if !still_same_ped {
                        continue;
                    }
                    let ped = unsafe { entity_to_guid(t, r.ped_addr) };
                    if !unsafe { entity_exists(t, ped) } {
                        continue;
                    }
                    if unsafe {
                        self.submit_npc_outfit(
                            t,
                            r.key,
                            r.ped_addr,
                            ped,
                            0,
                            &r.original,
                            true,
                            None,
                            0,
                            false,
                            false,
                        )
                    } {
                        return;
                    }
                    self.npc_strippers.restore_fail += 1;
                }
                if self.npc_strippers.restore_ok > 0 || self.npc_strippers.restore_fail > 0 {
                    tracing::info!(
                        restored_ok = self.npc_strippers.restore_ok,
                        restored_fail = self.npc_strippers.restore_fail,
                        "nude strippers: finished restoring outfits"
                    );
                    self.npc_strippers.restore_ok = 0;
                    self.npc_strippers.restore_fail = 0;
                }
            }
            if self.npc_needs_lower_tag {
                self.npc_needs_lower_tag = false;
                unsafe { self.sync_lower_tag(t) };
            }
            return;
        }

        // 3. Enabled: wait for catalog scan + ensure bare anatomy owners are requested.
        if !self.catalog.done || !t.ped_pool_ok {
            return;
        }
        if self.owners_state == 0 {
            unsafe { self.ensure_bare_owners(t) };
        }
        // Keep BARE_LOWER_TAG held while enabled so outfit captures/applies preserve female bare lower layers.
        if !self.npc_needs_lower_tag {
            self.npc_needs_lower_tag = true;
            unsafe { self.sync_lower_tag(t) };
        }

        if now.duration_since(self.npc_strippers.last_scan) < self.npc_strippers.next_scan_gap {
            return;
        }
        self.npc_strippers.last_scan = now;

        // Fast zero-syscall CPed pool scan using ReadableCache + PoolPedKey deduplication.
        let Some(raw) = (unsafe { read_raw_ped_pool(t.base, &mut self.npc_strippers.region_cache) }) else {
            self.npc_strippers.next_scan_gap = Duration::from_secs(1);
            return;
        };
        let slots = unsafe { std::slice::from_raw_parts(raw.slots as *const u32, raw.capacity as usize) };

        // Prune despawned peds in O(tracked) with ZERO native calls.
        self.npc_strippers
            .tracked
            .retain(|key, _| slots.get(key.slot_idx).copied() == Some(key.slot_state));
        self.npc_strippers
            .skip_until
            .retain(|key, until| *until > now && slots.get(key.slot_idx).copied() == Some(key.slot_state));

        let mut submitted_one = false;
        for (i, &state) in slots.iter().enumerate() {
            if (state & raw.mask) != raw.mask {
                continue;
            }
            let key = PoolPedKey { slot_idx: i, slot_state: state };
            // Already tracked or recently skipped and not due for recheck -> skip with ZERO natives!
            if let Some(tr) = self.npc_strippers.tracked.get(&key) {
                if now < tr.retry_after || now < tr.next_recheck {
                    continue;
                }
            } else if self.npc_strippers.skip_until.get(&key).is_some_and(|&until| now < until) {
                continue;
            }
            let ped_addr = raw.storage + i * raw.stride as usize;
            if !self
                .npc_strippers
                .region_cache
                .is_readable(ped_addr + 0x20, std::mem::size_of::<usize>())
            {
                continue;
            }
            let archetype = unsafe { ((ped_addr + 0x20) as *const usize).read_unaligned() };
            if archetype < 0x10000
                || !self
                    .npc_strippers
                    .region_cache
                    .is_readable(archetype + 0x60, std::mem::size_of::<u64>())
            {
                continue;
            }
            let model64 = unsafe { ((archetype + 0x60) as *const u64).read_unaligned() };
            if !is_female_stripper_model(model64) {
                continue;
            }

            let ped = unsafe { entity_to_guid(t, ped_addr) };
            if !ped.valid()
                || ped == player_ped
                || !unsafe { entity_exists(t, ped) }
                || unsafe { is_ped_a_player(t, ped) }
                || !unsafe { is_ped_human(t, ped) }
                || unsafe { is_ped_male(t, ped) }
            {
                continue;
            }

            let worn = unsafe { capture_ped_outfit(t, ped) };
            if worn.is_empty() || Self::contains_child_item(&worn) {
                self.npc_strippers.skip_until.insert(key, now + Duration::from_secs(10));
                continue;
            }
            let bare_upper = unsafe { self.pick_female_bare(t, &worn, true, true) };
            let bare_lower = unsafe { self.pick_female_bare(t, &worn, false, true) };
            let Some((target, stripped_count, has_upper, has_lower)) = build_female_stripper_bare_outfit(
                &self.catalog,
                &worn,
                |h| unsafe { is_defined_clothing(t, h) },
                bare_upper,
                bare_lower,
            ) else {
                if let Some(tr) = self.npc_strippers.tracked.get_mut(&key) {
                    tr.next_recheck = now + Duration::from_secs(10);
                } else {
                    self.npc_strippers.skip_until.insert(key, now + Duration::from_secs(10));
                }
                continue;
            };

            let original_if_strip = if self.npc_strippers.tracked.contains_key(&key) {
                None
            } else {
                Some(worn)
            };
            if unsafe {
                self.submit_npc_outfit(
                    t,
                    key,
                    ped_addr,
                    ped,
                    model64,
                    &target,
                    false,
                    original_if_strip,
                    stripped_count,
                    has_upper,
                    has_lower,
                )
            } {
                submitted_one = true;
                break;
            }
        }
        // Burst at 80ms while stripping newly spotted dancers; back off to 1s when idle (0 FPS impact).
        self.npc_strippers.next_scan_gap = if submitted_one {
            Duration::from_millis(80)
        } else {
            Duration::from_secs(1)
        };
    }
}

fn query_readable_region(addr: usize, len: usize) -> Option<(usize, usize)> {
    use windows_sys::Win32::System::Memory::{
        MEM_COMMIT, MEMORY_BASIC_INFORMATION, PAGE_EXECUTE_READ, PAGE_EXECUTE_READWRITE,
        PAGE_EXECUTE_WRITECOPY, PAGE_GUARD, PAGE_NOACCESS, PAGE_READONLY, PAGE_READWRITE,
        PAGE_WRITECOPY, VirtualQuery,
    };
    if addr < 0x10000 || len == 0 {
        return None;
    }
    let end = addr.checked_add(len)?;
    let mut mbi = MEMORY_BASIC_INFORMATION::default();
    let got = unsafe {
        VirtualQuery(
            addr as *const std::ffi::c_void,
            &mut mbi,
            std::mem::size_of::<MEMORY_BASIC_INFORMATION>(),
        )
    };
    if got == 0 || mbi.State != MEM_COMMIT {
        return None;
    }
    let prot = mbi.Protect;
    if (prot & (PAGE_GUARD | PAGE_NOACCESS)) != 0 {
        return None;
    }
    let readable = (prot
        & (PAGE_READONLY
            | PAGE_READWRITE
            | PAGE_WRITECOPY
            | PAGE_EXECUTE_READ
            | PAGE_EXECUTE_READWRITE
            | PAGE_EXECUTE_WRITECOPY))
        != 0;
    if !readable {
        return None;
    }
    let region_base = mbi.BaseAddress as usize;
    let region_end = region_base.saturating_add(mbi.RegionSize);
    (end <= region_end).then_some((region_base, region_end))
}

fn is_readable_mem(addr: usize, len: usize) -> bool {
    query_readable_region(addr, len).is_some()
}

#[cfg(all(windows, target_arch = "x86_64"))]
unsafe fn check_tls_slot(
    tls_array: usize,
    slot: u32,
    require_thread: Option<usize>,
    cache: &mut ReadableCache,
) -> bool {
    let entry_addr = tls_array.saturating_add(slot as usize * std::mem::size_of::<usize>());
    if !cache.is_readable(entry_addr, std::mem::size_of::<usize>()) {
        return false;
    }
    let block = unsafe { (entry_addr as *const usize).read_unaligned() };
    if block < 0x10000 || !cache.is_readable(block.saturating_add(0x1454), 0x30) {
        return false;
    }
    let tid = unsafe { ((block + 0x1454) as *const u32).read_unaligned() };
    if tid == u32::MAX {
        return false;
    }
    if let Some(expected) = require_thread {
        let cur_thread = unsafe { ((block + 0x1478) as *const usize).read_unaligned() };
        return cur_thread == expected;
    }
    true
}

#[cfg(all(windows, target_arch = "x86_64"))]
unsafe fn has_valid_title_thread_tls(base: usize, script_thread: usize, cache: &mut ReadableCache) -> bool {
    let tls_array: usize;
    unsafe {
        std::arch::asm!("mov {}, gs:[0x58]", out(reg) tls_array, options(nostack, readonly, preserves_flags));
    }
    if tls_array < 0x10000 {
        return false;
    }
    // Fast path: reuse the previously verified game TLS slot.
    let cached = GAME_TLS_SLOT.load(Ordering::Acquire);
    if cached >= 0 && unsafe { check_tls_slot(tls_array, cached as u32, None, cache) } {
        return true;
    }
    // Primary path on Leonida 6: `larp-loader` redirects the title's static TLS and zeroes the
    // image's `_tls_index`, storing the actual Windows TLS slot in `larp_loader::title_tls_index()`.
    if let Some(loader_slot) = larp_loader::title_tls_index() {
        if unsafe { check_tls_slot(tls_array, loader_slot, None, cache) } {
            GAME_TLS_SLOT.store(loader_slot as i32, Ordering::Release);
            tracing::info!(tls_slot = loader_slot, "personal wheel: locked onto larp-loader title TLS slot");
            return true;
        }
    }
    // Fallback 1: check PE `_tls_index` (RVA 0x06E08B2C).
    let idx_addr = base.saturating_add(RVA_GAME_TLS_INDEX);
    if cache.is_readable(idx_addr, 4) {
        let pe_slot = unsafe { (idx_addr as *const u32).read_unaligned() };
        if pe_slot < 1024 && unsafe { check_tls_slot(tls_array, pe_slot, Some(script_thread), cache) } {
            GAME_TLS_SLOT.store(pe_slot as i32, Ordering::Release);
            tracing::info!(tls_slot = pe_slot, "personal wheel: locked onto title PE TLS slot");
            return true;
        }
    }
    // Fallback 2: scan Windows TLS slots 0..128 for the slot holding `script_thread` at +0x1478.
    for slot in 0..128u32 {
        if unsafe { check_tls_slot(tls_array, slot, Some(script_thread), cache) } {
            GAME_TLS_SLOT.store(slot as i32, Ordering::Release);
            tracing::info!(tls_slot = slot, "personal wheel: located title TLS slot by scan");
            return true;
        }
    }
    false
}

#[cfg(not(all(windows, target_arch = "x86_64")))]
unsafe fn has_valid_title_thread_tls(_base: usize, _script_thread: usize, _cache: &mut ReadableCache) -> bool {
    false
}

/// Checks that `script_thread` is a running `scrThread` (`m_vmState == 1`, 1-byte field
/// verified by `cmp byte ptr [rcx + 0x10], 1` at `0x03DE256B`) with a non-empty frame
/// stack and valid title TLS before invoking RAGE natives.
unsafe fn script_thread_ready(base: usize, script_thread: usize, cache: &mut ReadableCache) -> bool {
    if !cache.is_readable(script_thread, 0x58) {
        return false;
    }
    let vm_state = unsafe { ((script_thread + 0x10) as *const u8).read_unaligned() };
    if vm_state != 1 {
        return false;
    }
    let frame_base = unsafe { ((script_thread + 0x40) as *const usize).read_unaligned() };
    let cur_frame = unsafe { ((script_thread + 0x48) as *const usize).read_unaligned() };
    if frame_base < 0x10000 || cur_frame < frame_base {
        return false;
    }
    unsafe { has_valid_title_thread_tls(base, script_thread, cache) }
}

/// Runs inside the title's script interpreter (`scrThread_interp`, `0x03DE2550`)
/// so every RAGE native has valid script-thread TLS and `scrCodeFrame`.
///
/// # Safety
/// Must only be called from the `scrThread_interp` detour on the script thread.
pub unsafe fn script_tick(script_thread: usize) {
    if !ARMED.load(Ordering::Acquire) {
        return;
    }
    // Zero-cost idle fast path: when the catalog scan finished, the Personal wheel is closed,
    // no commands or applies are in flight, and Nude Strippers is idle/off, exit immediately
    // with zero QPC calls, zero VirtualQuery syscalls, zero mutex locks, and zero natives.
    let urgent = WORK_PENDING.load(Ordering::Acquire);
    let wheel_on = WHEEL_ACTIVE_FLAG.load(Ordering::Acquire);
    let strippers_want = NUDE_STRIPPERS_ENABLED.load(Ordering::Acquire) || NPC_HAS_WORK.load(Ordering::Acquire);
    if CATALOG_DONE.load(Ordering::Acquire)
        && !urgent
        && !wheel_on
        && !HAS_PENDING_PLAYER.load(Ordering::Acquire)
        && !strippers_want
    {
        return;
    }

    thread_local! {
        static IN_TICK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
        static LAST_RUN: std::cell::Cell<Option<Instant>> = const { std::cell::Cell::new(None) };
        static TLS_CACHE: std::cell::RefCell<ReadableCache> = std::cell::RefCell::new(ReadableCache::default());
    }
    if IN_TICK.with(|c| c.replace(true)) {
        return;
    }
    struct Guard;
    impl Drop for Guard {
        fn drop(&mut self) {
            IN_TICK.with(|c| c.set(false));
        }
    }
    let _guard = Guard;

    let Some(t) = TARGETS.get() else { return };
    let now = Instant::now();
    let fast = urgent || wheel_on || HAS_PENDING_PLAYER.load(Ordering::Acquire) || NPC_FAST_TICK.load(Ordering::Acquire);
    let min_gap = if urgent {
        Duration::from_millis(8)
    } else if fast {
        Duration::from_millis(25)
    } else {
        Duration::from_millis(250)
    };
    if let Some(prev) = LAST_RUN.with(|c| c.get()) {
        if now.duration_since(prev) < min_gap {
            return;
        }
    }
    // Rate-limit readiness checks too so loading screens/menus never spam VirtualQuery.
    LAST_RUN.with(|c| c.set(Some(now)));
    let ready = TLS_CACHE.with(|c| {
        let mut cache = c.borrow_mut();
        unsafe { script_thread_ready(t.base, script_thread, &mut cache) }
    });
    if !ready {
        return;
    }

    let Ok(mut st) = ENGINE.try_lock() else { return };

    // 1. Finish incremental catalog scan once in-world.
    if !st.catalog.done {
        unsafe { st.catalog.scan_step(t.base, 2_500) };
        if st.catalog.done {
            CATALOG_DONE.store(true, Ordering::Release);
        }
    }

    let has_pending = st.pending.is_some();
    let strippers_active = NUDE_STRIPPERS_ENABLED.load(Ordering::Acquire) || st.npc_strippers.has_work();
    if !urgent && !has_pending && !wheel_on && !strippers_active {
        HAS_PENDING_PLAYER.store(false, Ordering::Release);
        NPC_HAS_WORK.store(false, Ordering::Release);
        return;
    }

    // Only stream bare anatomy owner models when the user actually enters PERSONAL, queues a
    // declothing action, or enables All strippers nude — never on normal WEAPONS wheel open.
    let need_bare_owners = IN_PERSONAL_FLAG.load(Ordering::Acquire) || urgent || strippers_active;
    if st.owners_state == 0 && st.catalog.done && need_bare_owners {
        unsafe { st.ensure_bare_owners(t) };
    }

    let ped = unsafe { player_ped_id(t) };
    if !unsafe { entity_exists(t, ped) } {
        return;
    }
    let ch = unsafe { player_char_hash(t) };
    if ped != st.ped || (ch != 0 && st.char_hash != 0 && ch != st.char_hash) {
        st.reset_for_new_ped(t, ped, ch);
    } else if st.char_hash == 0 && ch != 0 {
        st.char_hash = ch;
    }

    // 2. Poll any in-flight async outfit request.
    if let Some(p) = st.pending.as_mut() {
        let loaded = unsafe { request_loaded(t, p.req_id) };
        let elapsed = now.duration_since(p.started);
        if loaded {
            let p = st.pending.take().unwrap();
            let ok = unsafe { apply_request(t, p.ped, p.req_id) } || unsafe { coll_force_apply(t, p.coll, p.ped) };
            unsafe { coll_release(t, p.coll) };
            tracing::info!(ped_lo = format_args!("{:#018x}", p.ped.lo), ok, notice = %p.done_notice, "personal wheel: outfit applied");
            if ok {
                st.set_notice(p.done_notice);
                // Do NOT call `refresh_worn` immediately: `COPY_PED_OUTFIT_TO_COLLECTION` lags 1-2 frames
                // behind `APPLY_INVENTORY_ITEM_TO_PED`, and reading the stale pre-strip outfit would
                // prune our freshly saved `removed_by_slot` entries!
                st.suppress_prune_until = now + Duration::from_millis(650);
                st.rebuild_worn_buckets(Some(t), p.applied_items, false);
            } else {
                st.set_notice("COULD NOT APPLY OUTFIT");
            }
        } else if elapsed > Duration::from_millis(1200) && !p.fallback_tried {
            p.fallback_tried = true;
            let coll = p.coll;
            let p_ped = p.ped;
            if unsafe { coll_force_apply(t, coll, p_ped) } {
                let p = st.pending.take().unwrap();
                unsafe { coll_release(t, p.coll) };
                tracing::info!(ped_lo = format_args!("{:#018x}", p.ped.lo), notice = %p.done_notice, "personal wheel: outfit applied via fallback");
                st.set_notice(p.done_notice);
                st.suppress_prune_until = now + Duration::from_millis(650);
                st.rebuild_worn_buckets(Some(t), p.applied_items, false);
            }
        } else if elapsed > Duration::from_secs(6) {
            let p = st.pending.take().unwrap();
            unsafe { coll_release(t, p.coll) };
            st.set_notice("OUTFIT REQUEST TIMED OUT");
        }
    }

    // 3. Drain queued user commands when no outfit apply is in flight.
    if st.pending.is_none() {
        let next_cmd = {
            let mut q = COMMANDS.lock().unwrap_or_else(|e| e.into_inner());
            let cmd = q.pop_front();
            if cmd.is_none() && q.is_empty() {
                WORK_PENDING.store(false, Ordering::Release);
            }
            cmd
        };
        if let Some(cmd) = next_cmd {
            tracing::info!(?cmd, ped_lo = format_args!("{:#018x}", ped.lo), "personal wheel: executing command");
            match cmd {
                Command::Refresh => unsafe { st.refresh_worn(t, ped) },
                Command::ToggleSlot(idx) => unsafe { st.exec_toggle_slot(t, ped, idx) },
                Command::StripAll => unsafe { st.exec_strip_all(t, ped) },
                Command::RestoreAll => unsafe { st.exec_restore_all(t, ped) },
            }
        }
    }
    HAS_PENDING_PLAYER.store(st.pending.is_some(), Ordering::Release);

    // 4. Refresh worn snapshot periodically while the wheel is open.
    if wheel_on && st.pending.is_none() && now.duration_since(st.last_refresh) > Duration::from_millis(500) {
        unsafe { st.refresh_worn(t, ped) };
    }

    // 5. Run live female stripper declothing / restore pass when toggled in F10 -> Mods.
    if strippers_active {
        unsafe { st.tick_nude_strippers(t, ped, now) };
        let npc_work = st.npc_strippers.has_work();
        NPC_HAS_WORK.store(npc_work, Ordering::Release);
        NPC_FAST_TICK.store(npc_work && st.npc_strippers.needs_fast_tick(), Ordering::Release);
    } else {
        NPC_HAS_WORK.store(false, Ordering::Release);
        NPC_FAST_TICK.store(false, Ordering::Release);
    }

    // Push fresh overlay snapshot whenever the Personal wheel is shown.
    if wheel_on {
        let slots = st.build_slots_snapshot();
        let busy = st.pending.is_some();
        let notice = st.active_notice();
        drop(st);
        let ui = UI.lock().unwrap_or_else(|e| e.into_inner());
        ui.publish_with(slots, busy, notice);
    }
}

// ---------------------------------------------------------------------------
// Quick-Select Wheel Tab Switching & Input Interception (`gameinput.rs`)
// ---------------------------------------------------------------------------

// GameInput button bitmasks (must match `modules::gameinput`).
const BTN_A: u32 = 0x4;
const BTN_B: u32 = 0x8;
const BTN_X: u32 = 0x10;
const BTN_Y: u32 = 0x20;
const BTN_UP: u32 = 0x40;
const BTN_DOWN: u32 = 0x80;
const BTN_LEFT: u32 = 0x100;
const BTN_RIGHT: u32 = 0x200;
const BTN_LB: u32 = 0x400;
const BTN_RB: u32 = 0x800;

/// Simplified pad view passed in/out by `modules::gameinput`.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct WheelPad {
    pub buttons: u32,
    pub left_x: f32,
    pub left_y: f32,
    pub right_x: f32,
    pub right_y: f32,
    pub left_trigger: f32,
    pub right_trigger: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NativeTab {
    Weapons,
    Items,
}

struct WheelUiState {
    prev_wheel_open: bool,
    opened_with_lb: bool,
    last_lb_seen: Option<Instant>,
    native_tab: NativeTab,
    in_personal: bool,
    prev_buttons: u32,
    prev_vks: [bool; 7], // Enter, Space, R, F, Esc, E, LMB
    rb_swallow: bool,
    b_swallow: bool,
    selected: Option<u8>,
    selection_touched: bool,
    acted_this_visit: bool,
    mnk: bool,
    last_published_mode: WheelMode,
}

impl Default for WheelUiState {
    fn default() -> Self {
        Self {
            prev_wheel_open: false,
            opened_with_lb: false,
            last_lb_seen: None,
            native_tab: NativeTab::Weapons,
            in_personal: false,
            prev_buttons: 0,
            prev_vks: [false; 7],
            rb_swallow: false,
            b_swallow: false,
            selected: Some(SlotKind::Shirt as u8),
            selection_touched: false,
            acted_this_visit: false,
            mnk: false,
            last_published_mode: WheelMode::Hidden,
        }
    }
}

impl WheelUiState {
    fn mode(&self) -> WheelMode {
        if !self.prev_wheel_open || !self.opened_with_lb {
            WheelMode::Hidden
        } else if self.in_personal {
            WheelMode::Active
        } else {
            WheelMode::TabOnly
        }
    }

    fn publish_with(&self, slots: [SlotSnapshot; 8], busy: bool, notice: String) {
        let mode = self.mode();
        if mode == WheelMode::Hidden {
            larp_gpu::overlay::hide_personal();
            return;
        }
        larp_gpu::overlay::update_personal(PersonalWheelSnapshot {
            mode,
            selected: self.selected,
            mnk: self.mnk,
            busy,
            notice,
            slots,
        });
    }

    fn publish_from_engine(&self) {
        if self.mode() == WheelMode::Hidden {
            larp_gpu::overlay::hide_personal();
            return;
        }
        if let Ok(st) = ENGINE.try_lock() {
            let slots = st.build_slots_snapshot();
            let busy = st.pending.is_some();
            let notice = st.active_notice();
            drop(st);
            self.publish_with(slots, busy, notice);
        }
    }
}

static UI: LazyLock<Mutex<WheelUiState>> = LazyLock::new(Mutex::default);

/// Maps a 2D stick/cursor vector `(x, y)` (with `+y` up, `+x` right) to one of
/// the 8 radial slots (`0` = 12:00 Outerwear clockwise to `7` = 10:30 All).
pub fn slot_from_vector(x: f32, y: f32, deadzone: f32) -> Option<u8> {
    if x.hypot(y) < deadzone {
        return None;
    }
    // Clockwise angle from +Y (12 o'clock) in [0, 2*PI).
    let mut angle = x.atan2(y);
    if angle < 0.0 {
        angle += std::f32::consts::TAU;
    }
    let sector = ((angle + std::f32::consts::FRAC_PI_8) / std::f32::consts::FRAC_PI_4).floor() as u8 % 8;
    Some(sector)
}

/// Called from `modules::gameinput` once per input poll when the F10 settings menu is NOT open.
///
/// Handles the `WEAPONS -> ITEMS -> PERSONAL -> WEAPONS` tab cycle and masks game inputs while
/// the Personal tab is active so navigating clothing slots never triggers weapons or items.
pub fn process_input(pad: &mut WheelPad, raw_vks: &[u8], mnk: bool) -> bool {
    if !available() {
        return false;
    }
    let base = BASE_ADDR.load(Ordering::Acquire);
    let wheel_open = if base != 0 {
        crate::mouselook::radial_wheel_active_at(base)
    } else {
        crate::mouselook::radial_wheel_active()
    };
    process_input_with(wheel_open, pad, raw_vks, mnk, Instant::now())
}

/// Hides the Personal overlay immediately (e.g., when the F10 menu opens).
pub fn on_menu_opened() {
    let mut ui = UI.lock().unwrap_or_else(|e| e.into_inner());
    if ui.in_personal || ui.prev_wheel_open {
        ui.in_personal = false;
        ui.opened_with_lb = false;
        ui.prev_wheel_open = false;
        ui.rb_swallow = false;
        ui.b_swallow = false;
        ui.selection_touched = false;
        ui.last_published_mode = WheelMode::Hidden;
        IN_PERSONAL_FLAG.store(false, Ordering::Release);
        WHEEL_ACTIVE_FLAG.store(false, Ordering::Release);
        larp_gpu::overlay::hide_personal();
    }
}

fn process_input_with(
    wheel_open: bool,
    pad: &mut WheelPad,
    raw_vks: &[u8],
    mnk: bool,
    now: Instant,
) -> bool {
    let mut ui = UI.lock().unwrap_or_else(|e| e.into_inner());
    ui.mnk = mnk;

    let lb_down = (pad.buttons & BTN_LB) != 0;
    let rb_down = (pad.buttons & BTN_RB) != 0;
    let b_down = (pad.buttons & BTN_B) != 0;
    let prev_btns = ui.prev_buttons;
    let pressed = pad.buttons & !prev_btns;
    ui.prev_buttons = pad.buttons;

    let has_vk = |vk: u8| raw_vks.contains(&vk);
    let lmb_down = ui.in_personal
        && mnk
        && unsafe { windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(0x01) < 0 };
    let cur_vks = [
        has_vk(0x0D), // Enter
        has_vk(0x20), // Space
        has_vk(b'R'), // Strip all
        has_vk(b'F'), // Restore all
        has_vk(0x1B), // Esc
        has_vk(b'E'), // Next tab fallback
        lmb_down,     // Mouse left click (polled only while PERSONAL is active)
    ];
    let vk_edge = |i: usize| cur_vks[i] && !ui.prev_vks[i];
    let enter_edge = vk_edge(0) || vk_edge(1) || vk_edge(6);
    let strip_key_edge = vk_edge(2);
    let restore_key_edge = vk_edge(3);
    let esc_edge = vk_edge(4);
    ui.prev_vks = cur_vks;

    if lb_down {
        ui.last_lb_seen = Some(now);
    }
    if !rb_down {
        ui.rb_swallow = false;
    }
    if !b_down {
        ui.b_swallow = false;
    }

    let rb_edge = (pressed & BTN_RB) != 0;

    // Detect wheel open / close transitions.
    if wheel_open && !ui.prev_wheel_open {
        let lb_recent = lb_down
            || ui
                .last_lb_seen
                .is_some_and(|t| now.saturating_duration_since(t) < Duration::from_millis(350));
        ui.opened_with_lb = lb_recent;
        ui.native_tab = NativeTab::Weapons;
        ui.in_personal = false;
        ui.selection_touched = false;
        ui.acted_this_visit = false;
        IN_PERSONAL_FLAG.store(false, Ordering::Release);
        if lb_recent {
            WHEEL_ACTIVE_FLAG.store(true, Ordering::Release);
            queue_command(Command::Refresh);
        }
    } else if !wheel_open && ui.prev_wheel_open {
        // Quick-flick UX: if player aimed at a slot on PERSONAL and released LB without
        // pressing A/X/Y, toggle that slot — but never strip on mere browse without aiming.
        if ui.in_personal && !ui.acted_this_visit && ui.selection_touched {
            if let Some(sel) = ui.selected {
                queue_command(Command::ToggleSlot(sel));
            }
        }
        ui.in_personal = false;
        ui.opened_with_lb = false;
        ui.selection_touched = false;
        ui.acted_this_visit = false;
        ui.rb_swallow = false;
        ui.b_swallow = false;
        ui.last_published_mode = WheelMode::Hidden;
        IN_PERSONAL_FLAG.store(false, Ordering::Release);
        WHEEL_ACTIVE_FLAG.store(false, Ordering::Release);
        larp_gpu::overlay::hide_personal();
    }
    ui.prev_wheel_open = wheel_open;

    if !wheel_open || !ui.opened_with_lb {
        if ui.rb_swallow {
            pad.buttons &= !BTN_RB;
        }
        if ui.b_swallow {
            pad.buttons &= !BTN_B;
        }
        return false;
    }

    // Active quick-select wheel opened via LB/Tab.
    let mut state_changed = false;

    if !ui.in_personal {
        // On WEAPONS or ITEMS tab.
        if rb_edge {
            match ui.native_tab {
                NativeTab::Weapons => {
                    // Let RB pass through so the game switches WEAPONS -> ITEMS.
                    ui.native_tab = NativeTab::Items;
                }
                NativeTab::Items => {
                    // Swallow RB and mask sticks/buttons on this entry poll so the game
                    // stays cleanly on ITEMS underneath while we show PERSONAL.
                    ui.in_personal = true;
                    ui.selection_touched = false;
                    ui.acted_this_visit = false;
                    ui.rb_swallow = true;
                    IN_PERSONAL_FLAG.store(true, Ordering::Release);
                    pad.buttons &= BTN_LB;
                    pad.left_x = 0.0;
                    pad.left_y = 0.0;
                    pad.right_x = 0.0;
                    pad.right_y = 0.0;
                    pad.left_trigger = 0.0;
                    pad.right_trigger = 0.0;
                    queue_command(Command::Refresh);
                    state_changed = true;
                    tracing::info!("personal wheel: entered PERSONAL tab");
                }
            }
        } else {
            if ui.rb_swallow {
                pad.buttons &= !BTN_RB;
            }
            if ui.b_swallow {
                pad.buttons &= !BTN_B;
            }
        }
        if state_changed || ui.last_published_mode != ui.mode() {
            ui.last_published_mode = ui.mode();
            ui.publish_from_engine();
        }
        return ui.in_personal;
    }

    // Currently on the PERSONAL tab.
    if rb_edge {
        // Exit PERSONAL and allow this RB press through so the game switches ITEMS -> WEAPONS.
        ui.in_personal = false;
        ui.native_tab = NativeTab::Weapons;
        ui.rb_swallow = false;
        ui.b_swallow = false;
        ui.selection_touched = false;
        IN_PERSONAL_FLAG.store(false, Ordering::Release);
        ui.last_published_mode = ui.mode();
        ui.publish_from_engine();
        return false;
    }

    if (pressed & BTN_B) != 0 || esc_edge {
        // Back out to ITEMS tab cleanly, swallowing B until released so ITEMS doesn't see it.
        ui.in_personal = false;
        ui.rb_swallow = false;
        ui.b_swallow = b_down;
        ui.selection_touched = false;
        IN_PERSONAL_FLAG.store(false, Ordering::Release);
        pad.buttons &= !BTN_B;
        ui.last_published_mode = ui.mode();
        ui.publish_from_engine();
        return false;
    }

    // Selection via Right Stick (primary, matching GTA weapon wheel), Left Stick, or D-Pad.
    let prev_sel = ui.selected;
    if let Some(s) = slot_from_vector(pad.right_x, pad.right_y, 0.34) {
        ui.selected = Some(s);
        ui.selection_touched = true;
    } else if let Some(s) = slot_from_vector(pad.left_x, pad.left_y, 0.55) {
        ui.selected = Some(s);
        ui.selection_touched = true;
    } else {
        let dx = i32::from((pressed & BTN_RIGHT) != 0) - i32::from((pressed & BTN_LEFT) != 0);
        let dy = i32::from((pressed & BTN_UP) != 0) - i32::from((pressed & BTN_DOWN) != 0);
        if dx != 0 || dy != 0 {
            if let Some(s) = slot_from_vector(dx as f32, dy as f32, 0.5) {
                ui.selected = Some(s);
                ui.selection_touched = true;
            }
        }
    }
    if ui.selected != prev_sel {
        state_changed = true;
    }

    // Actions while on PERSONAL tab (keep wheel open so multiple pieces can be toggled smoothly).
    if (pressed & BTN_A) != 0 || enter_edge {
        if let Some(sel) = ui.selected {
            queue_command(Command::ToggleSlot(sel));
            ui.acted_this_visit = true;
            state_changed = true;
        }
    } else if (pressed & BTN_X) != 0 || strip_key_edge {
        queue_command(Command::StripAll);
        ui.acted_this_visit = true;
        state_changed = true;
    } else if (pressed & BTN_Y) != 0 || restore_key_edge {
        queue_command(Command::RestoreAll);
        ui.acted_this_visit = true;
        state_changed = true;
    }

    // Mask inputs reaching the game: keep ONLY LB held so the game keeps the wheel open,
    // world blurred, and slow-mo active, while zeroing sticks/triggers/action buttons.
    pad.buttons &= BTN_LB;
    pad.left_x = 0.0;
    pad.left_y = 0.0;
    pad.right_x = 0.0;
    pad.right_y = 0.0;
    pad.left_trigger = 0.0;
    pad.right_trigger = 0.0;

    if state_changed || ui.last_published_mode != ui.mode() {
        ui.last_published_mode = ui.mode();
        ui.publish_from_engine();
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    static TEST_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn radial_slot_mapping_matches_clockwise_wheel() {
        assert_eq!(slot_from_vector(0.0, 0.0, 0.34), None);
        assert_eq!(slot_from_vector(0.0, 1.0, 0.34), Some(0)); // 12:00 Outerwear
        assert_eq!(slot_from_vector(0.7, 0.7, 0.34), Some(1)); // 1:30 Shirt
        assert_eq!(slot_from_vector(1.0, 0.0, 0.34), Some(2)); // 3:00 Bra
        assert_eq!(slot_from_vector(0.7, -0.7, 0.34), Some(3)); // 4:30 Accessories
        assert_eq!(slot_from_vector(0.0, -1.0, 0.34), Some(4)); // 6:00 Shoes
        assert_eq!(slot_from_vector(-0.7, -0.7, 0.34), Some(5)); // 7:30 Underwear
        assert_eq!(slot_from_vector(-1.0, 0.0, 0.34), Some(6)); // 9:00 Pants
        assert_eq!(slot_from_vector(-0.7, 0.7, 0.34), Some(7)); // 10:30 All
    }

    #[test]
    fn catalog_classifies_clothing_and_protects_body_and_children() {
        let sc = SlotCatalog::default();
        // Lucia essential upper/lower/head must NEVER be classified as removable.
        assert_eq!(sc.classify(0x492E_EE75, true), None);
        assert_eq!(sc.classify(0x07D2_7AF3, true), None);
        assert_eq!(sc.classify(0x144E_6EE3, true), None);
        // Jason lower base layer must NEVER be stripped.
        assert_eq!(sc.classify(cat::JASON_LOWER_LAYER, true), None);
        // Pubic hair & bare layers must NEVER be classified as removable clothing.
        assert_eq!(sc.classify(cat::LUCIA_PUBIC_HAIR, true), None);
        assert_eq!(sc.classify(0xC132_81A0, true), None);
        // Child item safety gate must catch every child item.
        assert!(EngineState::contains_child_item(&[Item { h: cat::CHILD_ITEMS[0], v: 0 }]));
        assert!(!EngineState::contains_child_item(&[Item { h: 0x492E_EE75, v: cat::PLAIN_VARIANT }]));

        // Every binary-searched table MUST be strictly sorted ascending as u32!
        for (name, table) in [
            ("STORY_ESSENTIAL_ITEMS", cat::STORY_ESSENTIAL_ITEMS),
            ("CHILD_ITEMS", cat::CHILD_ITEMS),
            ("BODY_UPPER", cat::BODY_UPPER),
            ("BODY_LOWER", cat::BODY_LOWER),
            ("HEADS", cat::HEADS),
            ("APPEAR", cat::APPEAR),
            ("PUBIC", cat::PUBIC),
            ("BARE_LAYERS", cat::BARE_LAYERS),
            ("BOTTOMS", cat::BOTTOMS),
            ("CLOTHING", cat::CLOTHING),
            ("WARDROBE_ALL", cat::WARDROBE_ALL),
        ] {
            assert!(table.windows(2).all(|w| w[0] < w[1]), "{name} must be strictly sorted ascending");
        }
        assert!(
            cat::WARDROBE_PIECES.windows(2).all(|w| w[0].0 < w[1].0),
            "WARDROBE_PIECES must be strictly sorted ascending"
        );
        // Verify every STORY_ESSENTIAL_ITEMS entry (including >= 0x8000_0000) is protected.
        for &h in cat::STORY_ESSENTIAL_ITEMS {
            assert_eq!(sc.classify(h, true), None, "essential item {h:#010x} must never strip");
        }
    }

    #[test]
    fn wheel_tab_cycles_weapons_items_personal_weapons() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let t0 = Instant::now();
        // Reset global UI state for deterministic test.
        *UI.lock().unwrap() = WheelUiState::default();
        COMMANDS.lock().unwrap().clear();

        // 1. Hold LB to open wheel -> starts on Weapons (not taking over).
        let mut pad = WheelPad { buttons: BTN_LB, ..Default::default() };
        assert!(!process_input_with(true, &mut pad, &[], false, t0));
        assert_eq!(pad.buttons, BTN_LB);

        // 2. Tap RB -> passes through to game (Weapons -> Items).
        pad = WheelPad { buttons: BTN_LB | BTN_RB, ..Default::default() };
        assert!(!process_input_with(true, &mut pad, &[], false, t0 + Duration::from_millis(50)));
        assert_eq!(pad.buttons, BTN_LB | BTN_RB);

        // Release RB.
        pad = WheelPad { buttons: BTN_LB, ..Default::default() };
        assert!(!process_input_with(true, &mut pad, &[], false, t0 + Duration::from_millis(100)));

        // 3. Tap RB again -> swallowed, enters PERSONAL tab!
        pad = WheelPad { buttons: BTN_LB | BTN_RB, ..Default::default() };
        assert!(process_input_with(true, &mut pad, &[], false, t0 + Duration::from_millis(150)));
        assert_eq!(pad.buttons, BTN_LB); // RB swallowed!

        // Release RB while still on PERSONAL.
        pad = WheelPad { buttons: BTN_LB, right_x: 1.0, right_y: 0.0, ..Default::default() };
        assert!(process_input_with(true, &mut pad, &[], false, t0 + Duration::from_millis(200)));
        assert_eq!(pad.right_x, 0.0); // Stick masked from game!
        assert_eq!(UI.lock().unwrap().selected, Some(SlotKind::Bra as u8));

        // 4. Press A on Bra -> queues ToggleSlot(Bra), masks A from game.
        pad = WheelPad { buttons: BTN_LB | BTN_A, ..Default::default() };
        assert!(process_input_with(true, &mut pad, &[], false, t0 + Duration::from_millis(250)));
        assert_eq!(pad.buttons, BTN_LB);

        // 5. Tap RB -> exits PERSONAL and passes RB through to game (Items -> Weapons).
        pad = WheelPad { buttons: BTN_LB | BTN_RB, ..Default::default() };
        assert!(!process_input_with(true, &mut pad, &[], false, t0 + Duration::from_millis(300)));
        assert_eq!(pad.buttons, BTN_LB | BTN_RB);

        // Clean up.
        pad = WheelPad::default();
        let _ = process_input_with(false, &mut pad, &[], false, t0 + Duration::from_millis(350));
    }

    #[test]
    fn radio_wheel_without_lb_does_not_activate_personal() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let t0 = Instant::now();
        *UI.lock().unwrap() = WheelUiState::default();
        COMMANDS.lock().unwrap().clear();

        // Wheel opens without LB (e.g., D-Pad Left radio wheel).
        let mut pad = WheelPad { buttons: BTN_LEFT, ..Default::default() };
        assert!(!process_input_with(true, &mut pad, &[], false, t0));
        assert_eq!(UI.lock().unwrap().mode(), WheelMode::Hidden);

        // RB must not enter Personal on the radio wheel.
        pad = WheelPad { buttons: BTN_LEFT | BTN_RB, ..Default::default() };
        assert!(!process_input_with(true, &mut pad, &[], false, t0 + Duration::from_millis(40)));
        assert_eq!(pad.buttons, BTN_LEFT | BTN_RB);
        assert_eq!(UI.lock().unwrap().mode(), WheelMode::Hidden);
    }

    #[test]
    fn quick_flick_release_toggles_only_when_no_explicit_button_pressed() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let t0 = Instant::now();
        *UI.lock().unwrap() = WheelUiState::default();
        COMMANDS.lock().unwrap().clear();

        // Enter Personal (LB -> RB -> release -> RB).
        let mut pad = WheelPad { buttons: BTN_LB, ..Default::default() };
        let _ = process_input_with(true, &mut pad, &[], false, t0);
        pad.buttons = BTN_LB | BTN_RB;
        let _ = process_input_with(true, &mut pad, &[], false, t0 + Duration::from_millis(20));
        pad.buttons = BTN_LB;
        let _ = process_input_with(true, &mut pad, &[], false, t0 + Duration::from_millis(40));
        pad.buttons = BTN_LB | BTN_RB;
        assert!(process_input_with(true, &mut pad, &[], false, t0 + Duration::from_millis(60)));
        COMMANDS.lock().unwrap().clear(); // ignore Refresh commands

        // Aim at Pants (left = slot 6) and release LB -> should queue ToggleSlot(6).
        pad = WheelPad { buttons: BTN_LB, right_x: -1.0, right_y: 0.0, ..Default::default() };
        assert!(process_input_with(true, &mut pad, &[], false, t0 + Duration::from_millis(80)));
        pad = WheelPad::default();
        let _ = process_input_with(false, &mut pad, &[], false, t0 + Duration::from_millis(120));
        let queued: Vec<_> = COMMANDS.lock().unwrap().drain(..).collect();
        assert!(matches!(queued.as_slice(), [Command::ToggleSlot(6)]));

        // Browsing PERSONAL without touching the stick and releasing LB must NOT strip!
        pad = WheelPad { buttons: BTN_LB, ..Default::default() };
        let _ = process_input_with(true, &mut pad, &[], false, t0 + Duration::from_millis(200));
        pad.buttons = BTN_LB | BTN_RB;
        let _ = process_input_with(true, &mut pad, &[], false, t0 + Duration::from_millis(220));
        pad.buttons = BTN_LB;
        let _ = process_input_with(true, &mut pad, &[], false, t0 + Duration::from_millis(240));
        pad.buttons = BTN_LB | BTN_RB;
        assert!(process_input_with(true, &mut pad, &[], false, t0 + Duration::from_millis(260)));
        COMMANDS.lock().unwrap().clear();
        pad = WheelPad::default();
        let _ = process_input_with(false, &mut pad, &[], false, t0 + Duration::from_millis(300));
        assert!(COMMANDS.lock().unwrap().is_empty(), "browse-and-release must not strip");
    }

    #[test]
    fn optimistic_apply_preserves_removed_items_for_restore() {
        let mut st = EngineState::default();
        // Pick a real named shirt piece from the compiled catalog.
        let shirt_hash = cat::WARDROBE_PIECES
            .iter()
            .find(|&&(_, b)| b == cat::BUCKET_SHIRT)
            .expect("shirt in catalog")
            .0;
        let shirt = Item { h: shirt_hash, v: 0 };
        st.removed_by_slot[SlotKind::Shirt as usize].push(shirt);

        // Optimistic update after strip (allow_prune_removed = false) must keep saved shirt.
        st.rebuild_worn_buckets(None, vec![], false);
        assert_eq!(st.removed_by_slot[SlotKind::Shirt as usize], vec![shirt]);
        let snap = st.build_slots_snapshot();
        assert_eq!(snap[SlotKind::Shirt as usize].status, SlotStatus::Removed);
        assert_eq!(snap[SlotKind::All as usize].status, SlotStatus::Removed);

        // Once the game actually re-equips the shirt later (allow_prune_removed = true),
        // the saved copy is cleared and the slot returns to Worn.
        st.rebuild_worn_buckets(None, vec![shirt], true);
        assert!(st.removed_by_slot[SlotKind::Shirt as usize].is_empty());
        let snap = st.build_slots_snapshot();
        assert_eq!(snap[SlotKind::Shirt as usize].status, SlotStatus::Worn);
    }

    #[test]
    fn female_stripper_model_filter_matches_only_adult_female_dancers() {
        // Must match all 5 verified adult female stripper / club dancer models.
        assert!(is_female_stripper_model(0x56B0_67BC_55B5_3E42)); // s_f_x_pg_stripclubdancers_00
        assert!(is_female_stripper_model(0xFCEB_0D55_B80D_CC92)); // s_f_y_aa_dancernine1nine_00
        assert!(is_female_stripper_model(0xE40E_6405_A4E8_DE3C)); // s_f_y_aa_dancernine1ninecuban_00
        assert!(is_female_stripper_model(0x7591_E369_2BC9_A4F6)); // cs_bar_dancer
        assert!(is_female_stripper_model(0xE4E6_C122_9DE1_FF1F)); // cs_courtney_maypole

        // Must strictly reject male strippers, protagonists, bar staff, and unknown models.
        assert!(!is_female_stripper_model(0x942F_5BDE_1F19_E3B2)); // s_m_x_pg_stripclubdelights_00
        assert!(!is_female_stripper_model(0x97EB_860B_08D7_BFB4)); // cs_lance_the_dancer
        assert!(!is_female_stripper_model(0xD4FA_421C_0848_E9BF)); // s_f_x_pg_stripclubbarstaff_00
        assert!(!is_female_stripper_model(STORY_LUCIA_MODEL));
        assert!(!is_female_stripper_model(STORY_JASON_MODEL));
        assert!(!is_female_stripper_model(0));
    }

    #[test]
    fn stripper_bare_outfit_removes_100_percent_clothing_and_protects_body_and_children() {
        let sc = SlotCatalog::default();
        let head = Item { h: cat::HEADS[0], v: 0 };
        let body_u = Item { h: cat::BODY_UPPER[0], v: 0 };
        let body_l = Item { h: cat::BODY_LOWER[0], v: 0 };
        let mut worn = vec![head, body_u, body_l];
        // Add one piece from every single clothing bucket (0..=6: Outerwear..Pants, incl. Shoes & Accessories).
        for bucket in 0..7u8 {
            let h = cat::WARDROBE_PIECES
                .iter()
                .find(|&&(_, b)| b == bucket)
                .expect("bucket in catalog")
                .0;
            worn.push(Item { h, v: 0 });
        }

        let bare_u = 0x768F_20FB;
        let bare_l = 0x2DD2_4E78;
        let (target, stripped, has_u, has_l) =
            build_female_stripper_bare_outfit(&sc, &worn, |_| false, Some(bare_u), Some(bare_l))
                .expect("stripper outfit strips cleanly");
        assert_eq!(stripped, 7);
        assert!(has_u);
        assert!(has_l);
        // Must preserve head + body parts and attach both bare upper & lower layers.
        assert_eq!(target.len(), 5);
        assert!(target.contains(&head));
        assert!(target.contains(&body_u));
        assert!(target.contains(&body_l));
        assert!(target.iter().any(|i| i.h == bare_u));
        assert!(target.iter().any(|i| i.h == bare_l));

        // Running again on the already-nude outfit is a clean no-op (prevents re-apply loops).
        assert!(build_female_stripper_bare_outfit(&sc, &target, |_| false, Some(bare_u), Some(bare_l)).is_none());

        // Child item safety gate: must refuse completely if any child item is present.
        let mut with_child = worn.clone();
        with_child.push(Item { h: cat::CHILD_ITEMS[0], v: 0 });
        assert!(build_female_stripper_bare_outfit(&sc, &with_child, |_| false, Some(bare_u), Some(bare_l)).is_none());

        // Must refuse if removing clothing would leave zero body items.
        let cloth_only = worn[3..].to_vec();
        assert!(build_female_stripper_bare_outfit(&sc, &cloth_only, |_| false, Some(bare_u), Some(bare_l)).is_none());
    }

    #[test]
    fn readable_region_cache_hits_cached_ranges_and_rejects_invalid() {
        let mut cache = ReadableCache::default();
        assert!(!cache.is_readable(0, 8));
        assert!(!cache.is_readable(0x1000, 8));
        assert!(!cache.is_readable(usize::MAX - 4, 8));

        let local_buf = [0xAAu64; 16];
        let ptr = local_buf.as_ptr() as usize;
        assert!(cache.is_readable(ptr, 8));
        assert_eq!(cache.count, 1);
        // Subsequent lookups in the same stack/heap page hit the cache with zero extra entries.
        assert!(cache.is_readable(ptr + 64, 8));
        assert_eq!(cache.count, 1);
    }

    #[test]
    fn pool_key_dedup_and_rapid_toggle_preserve_original_stripper_outfit() {
        let now = Instant::now();
        let mut npc = NpcStripperState::default();
        let key1 = PoolPedKey { slot_idx: 12, slot_state: 0x0001_FFFF };
        let key2 = PoolPedKey { slot_idx: 19, slot_state: 0x0002_FFFF };
        let orig1 = vec![Item { h: cat::HEADS[0], v: 0 }, Item { h: 0x1111_2222, v: 0 }];
        let orig2 = vec![Item { h: cat::HEADS[0], v: 0 }, Item { h: 0x3333_4444, v: 0 }];

        npc.tracked.insert(
            key1,
            TrackedStripper {
                ped_addr: 0x1000_0000,
                original: orig1.clone(),
                retry_after: now,
                next_recheck: now + Duration::from_secs(10),
            },
        );
        npc.tracked.insert(
            key2,
            TrackedStripper {
                ped_addr: 0x1000_2000,
                original: orig2.clone(),
                retry_after: now,
                next_recheck: now + Duration::from_secs(10),
            },
        );

        // Toggling OFF moves every tracked stripper into restore_queue exactly once.
        assert_eq!(npc.enqueue_all_restores(), 2);
        assert!(npc.tracked.is_empty());
        assert_eq!(npc.restore_queue.len(), 2);
        assert!(npc.needs_fast_tick());

        // Rapid toggle back ON mid-restore reclaims un-restored originals without losing them.
        let _ = npc.restore_queue.pop_front(); // suppose 1 already restored
        npc.reclaim_pending_restores(now);
        assert!(npc.restore_queue.is_empty());
        assert_eq!(npc.tracked.len(), 1);
        let remaining = npc.tracked.values().next().unwrap();
        assert!(remaining.original == orig1 || remaining.original == orig2);
    }
}
