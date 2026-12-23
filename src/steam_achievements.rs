//! Steam achievements bridge for the native arm64 Cave Story+ runtime.
//!
//! Loads Valve's universal `libsteam_api.dylib` from the executable's directory
//! at runtime via dlopen (no link-time dependency or rpath changes required) and
//! unlocks achievements using the flat Steamworks interface.

use chrono::Datelike;
use std::collections::HashSet;
use std::ffi::{c_char, c_void, CString};
use std::sync::{LazyLock, Mutex};

use crate::game::inventory::Inventory;
use crate::game::shared_game_state::SharedGameState;
use crate::game::weapon::WeaponType;
use crate::game::player::Player;

const RTLD_NOW: i32 = 0x2;
const RTLD_LOCAL: i32 = 0x0;

type InitSafeFn = unsafe extern "C" fn() -> bool;
type UserStatsFn = unsafe extern "C" fn() -> *mut c_void;
type SetAchievementFn = unsafe extern "C" fn(*mut c_void, *const c_char) -> bool;
type StoreAchievementsFn = unsafe extern "C" fn(*mut c_void) -> bool;
type GetAchievementFn = unsafe extern "C" fn(*mut c_void, *const c_char, *mut bool) -> bool;

#[link(name = "dl")]
extern "C" {
    fn dlopen(path: *const c_char, flags: i32) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
}

struct SteamApi {
    _handle: *mut c_void,
    stats: *mut c_void,
    set_achievement: SetAchievementFn,
    store_achievements: StoreAchievementsFn,
    get_achievement: GetAchievementFn,
}

unsafe impl Send for SteamApi {}
unsafe impl Sync for SteamApi {}

static API: Mutex<Option<SteamApi>> = Mutex::new(None);
static UNLOCKED: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(|| Mutex::new(HashSet::new()));
static POLL_COUNTER: Mutex<u32> = Mutex::new(0);

/// Mapping from Cave Story+ `<ACHxxxx>` TSC opcode indices to Steam API names.
/// Derived from the decrypted legacy CS+ TSC scripts and Steam's achievement table.
const ACH_MAP: &[&str] = &[
    // 0..22: weapons / items / equipment (normally triggered by engine code)
    "polestar", "fireball", "bubbline", "missile", "supermissile", "machinegun", "snake", "spur", "blade", "nemesis",
    "map", "chako", "lifepot", "towrope", "panties", "whimsical", "barrier", "alien", "counter", "turbocharge",
    "little", "pignon", "ironbond",
    // 23..26: reserved
    "", "", "", "",
    // 27..35: first Boss / story block (internal_key 280..287)
    "balrog1", "igor", "", "balrog2", "balfrog", "curlyfight", "omega", "tragedy", "puu",
    // 36..67: second block (internal_key 512..543, offset +476)
    "monsterx", "balrog3", "core", "ironhead", "sisters", "ogre", "misery", "doctor1", "doctor2", "undeadcore",
    "gclone", "heavypress", "ballos", "endbad", "endnorm", "endgood", "endmask",
    "lowhp1", "lowhp2", "wimp", "bamf", "hellrun", "hellranks", "hellranka", "hellrankb", "hellrankc",
    "bossrun", "bossranks", "bossranka", "bossrankb", "bossrankc", "windranks",
    // 68..69: reserved
    "", "",
    // 70..82: third block (internal_key 768..780, offset +698)
    "windranka", "windrankb", "windrankc", "birthday", "eggfish", "omegadog", "savecurly",
    "fullmissile", "fulllife", "homesweet", "torokostick", "powerkings", "festivus",
];

fn symbol<T>(handle: *mut c_void, name: &str) -> Option<T> {
    let c = CString::new(name).ok()?;
    let ptr = unsafe { dlsym(handle, c.as_ptr()) };
    if ptr.is_null() { None } else { Some(unsafe { std::mem::transmute_copy(&ptr) }) }
}

/// Initialize the Steamworks connection. Call once at game startup.
pub fn init() {
    let exe = match std::env::current_exe() {
        Ok(p) => p,
        Err(e) => {
            log::warn!("[steam-ach] cannot locate executable: {}", e);
            return;
        }
    };
    let lib = match exe.parent() {
        Some(p) => p.join("libsteam_api.dylib"),
        None => return,
    };
    let c_path = match CString::new(lib.to_string_lossy().as_bytes()) {
        Ok(c) => c,
        Err(_) => return,
    };

    let handle = unsafe { dlopen(c_path.as_ptr(), RTLD_NOW | RTLD_LOCAL) };
    if handle.is_null() {
        log::info!("[steam-ach] libsteam_api.dylib not loaded (standalone launch; overlay/achievements need Steam launch)");
        return;
    }

    let init_safe: Option<InitSafeFn> = symbol(handle, "SteamAPI_InitSafe");
    let user_stats: Option<UserStatsFn> = symbol(handle, "SteamAPI_SteamUserStats_v013");
    let set_ach: Option<SetAchievementFn> = symbol(handle, "SteamAPI_ISteamUserStats_SetAchievement");
    let store_ach: Option<StoreAchievementsFn> = symbol(handle, "SteamAPI_ISteamUserStats_StoreStats");
    let get_ach: Option<GetAchievementFn> = symbol(handle, "SteamAPI_ISteamUserStats_GetAchievement");

    let (Some(init_safe), Some(user_stats), Some(set_ach), Some(store_ach), Some(get_ach)) =
        (init_safe, user_stats, set_ach, store_ach, get_ach)
    else {
        log::warn!("[steam-ach] missing Steamworks flat API symbols");
        return;
    };

    if !unsafe { init_safe() } {
        log::warn!("[steam-ach] SteamAPI_InitSafe failed");
        return;
    }

    let stats = unsafe { user_stats() };
    if stats.is_null() {
        log::warn!("[steam-ach] ISteamUserStats unavailable");
        return;
    }

    log::info!("[steam-ach] bridge initialized");
    *API.lock().unwrap() = Some(SteamApi {
        _handle: handle,
        stats,
        set_achievement: set_ach,
        store_achievements: store_ach,
        get_achievement: get_ach,
    });
}

/// Unlock an achievement by its Steam API name (idempotent).
pub fn unlock(name: &str) {
    if name.is_empty() {
        return;
    }
    let guard = API.lock().unwrap();
    let api = match guard.as_ref() {
        Some(a) => a,
        None => return,
    };
    let mut unlocked = UNLOCKED.lock().unwrap();
    if unlocked.contains(name) {
        return;
    }
    let c_name = match CString::new(name) {
        Ok(c) => c,
        Err(_) => return,
    };
    let mut achieved = false;
    unsafe {
        (api.get_achievement)(api.stats, c_name.as_ptr(), &mut achieved);
        if achieved {
            unlocked.insert(name.to_string());
            return;
        }
        let ok = (api.set_achievement)(api.stats, c_name.as_ptr());
        if ok {
            (api.store_achievements)(api.stats);
            unlocked.insert(name.to_string());
        }
        log::info!("[steam-ach] unlock {}: {}", name, ok);
    }
}

/// Called by the TSC `<ACHxxxx>` opcode.
pub fn unlock_by_ach_index(idx: u32) {
    let name = ACH_MAP.get(idx as usize).copied().unwrap_or("");
    log::info!("[steam-ach] TSC <ACH{:04}> -> {}", idx, name);
    unlock(name);
}

fn has_weapon(inv: &Inventory, w: WeaponType) -> bool {
    inv.has_weapon(w)
}

/// Poll state-derived achievements (weapons, items, equipment, seasonal).
/// Called at a low frequency from the main game loop.
pub fn poll(state: &SharedGameState, player: &Player, inventory: &Inventory) {
    if API.lock().unwrap().is_none() {
        return;
    }

    let mut counter = POLL_COUNTER.lock().unwrap();
    *counter = counter.wrapping_add(1);
    if *counter % 15 != 0 {
        return;
    }

    // Weapons
    if has_weapon(inventory, WeaponType::PolarStar) { unlock("polestar"); }
    if has_weapon(inventory, WeaponType::Fireball) { unlock("fireball"); }
    if has_weapon(inventory, WeaponType::Bubbler) { unlock("bubbline"); }
    if has_weapon(inventory, WeaponType::MissileLauncher) { unlock("missile"); }
    if has_weapon(inventory, WeaponType::SuperMissileLauncher) { unlock("supermissile"); }
    if has_weapon(inventory, WeaponType::MachineGun) { unlock("machinegun"); }
    if has_weapon(inventory, WeaponType::Snake) { unlock("snake"); }
    if has_weapon(inventory, WeaponType::Spur) { unlock("spur"); }
    if has_weapon(inventory, WeaponType::Blade) { unlock("blade"); }
    if has_weapon(inventory, WeaponType::Nemesis) { unlock("nemesis"); }

    // Inventory items (Cave Story item IDs)
    if inventory.has_item(2) { unlock("map"); }               // Map System
    if inventory.has_item(37) { unlock("chako"); }            // Chako's Rouge
    if inventory.has_item(15) { unlock("lifepot"); }          // Life Pot
    if inventory.has_item(30) { unlock("towrope"); }          // Tow Rope
    if inventory.has_item(35) { unlock("panties"); }          // Curly's Panties
    if inventory.has_item(22) { unlock("counter"); }          // 290 Counter
    if inventory.has_item(32) { unlock("little"); }           // Mister Little
    if inventory.has_item(34) { unlock("pignon"); }           // Ma Pignon
    if inventory.has_item(39) { unlock("ironbond"); }         // Iron Bond
    if inventory.has_item(36) { unlock("alien"); }            // Alien Medal
    if inventory.has_item(31) { unlock("ogre"); }             // Medal of the Red Ogre

    // Equipment bits
    if player.equip.has_arms_barrier() { unlock("barrier"); }
    if player.equip.has_turbocharge() { unlock("turbocharge"); }
    if player.equip.has_whimsical_star() { unlock("whimsical"); }

    // Date-specific achievements in the original CS+ (April 29 / Dec 23-30)
    let now = chrono::Local::now();
    if now.month() == 4 && now.day() == 29 { unlock("birthday"); }
    if now.month() == 12 && (23..=30).contains(&now.day()) { unlock("festivus"); }
}
