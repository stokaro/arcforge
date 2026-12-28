//! The trial and the purchases of the ArcForge application from the Mac App
//! Store (#1162).
//!
//! The Swift part asks StoreKit 2 and shows the window. It says what was bought,
//! and this part decides what the user has and sets it in the core
//! ([`arcforge_core::level`]). Only the build for the store has the Swift part;
//! in the others [`start`] and [`show`] do nothing.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use arcforge_core::Level;
use serde::{Deserialize, Serialize};

mod abi;

/// The products in App Store Connect. All are bought once and kept. An ID can
/// never be changed or used again.
pub const TRIAL: &str = "com.stokaro.arcforge.trial";
pub const PRO: &str = "com.stokaro.arcforge.pro";
pub const ULTIMATE: &str = "com.stokaro.arcforge.ultimate";
/// The step from Pro to Ultimate, offered only to those who have Pro.
pub const UPGRADE: &str = "com.stokaro.arcforge.ultimate.upgrade";

/// How long everything can be tried. The name of [`TRIAL`] in App Store Connect
/// says it too, as Apple wants (guideline 3.1.1).
pub const TRIAL_DAYS: u16 = 14;
const DAY: Duration = Duration::from_secs(24 * 60 * 60);

/// Whether this build sells anything.
pub const SELLS: bool = cfg!(all(target_os = "macos", arcforge_variant = "app-store"));

/// The trial of everything for a limited time.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Trial {
    /// Never started with this Apple Account.
    Available {
        days: u16,
    },
    Running {
        until: SystemTime,
    },
    /// It ended, Ultimate was bought, or the App Store has not answered yet.
    #[default]
    Over,
}

/// What the App Store says. The purchases are those that StoreKit verified and
/// that were not refunded or taken back.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Facts {
    purchases: Vec<Purchase>,
    /// The App Store offers the trial at the moment.
    trial_offered: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Purchase {
    product: String,
    /// In milliseconds since 1970.
    bought_at: i64,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct State {
    level: Level,
    owned: Level,
    trial: Trial,
}

/// What a user with these purchases has at `now`.
fn decide(facts: &Facts, now: SystemTime) -> State {
    let bought = |product: &str| facts.purchases.iter().any(|one| one.product == product);
    // The upgrade costs only the difference between Pro and Ultimate. If it gave
    // Ultimate alone, somebody could buy Pro and the upgrade, ask for the money
    // for Pro back, and keep everything for the difference. Something was paid
    // for all the same, so Pro stays.
    let owned = if bought(ULTIMATE) || bought(UPGRADE) && bought(PRO) {
        Level::Ultimate
    } else if bought(PRO) || bought(UPGRADE) {
        Level::Pro
    } else {
        Level::Free
    };
    let until = (facts.purchases.iter())
        .filter(|one| one.product == TRIAL)
        .filter_map(|one| {
            let bought_at = Duration::from_millis(u64::try_from(one.bought_at).ok()?);
            UNIX_EPOCH.checked_add(bought_at + DAY * u32::from(TRIAL_DAYS))
        })
        .max();
    let trial = match until {
        _ if owned == Level::Ultimate => Trial::Over,
        // It stays to its end when Pro is bought meanwhile. A trial that starts
        // in the future means a clock that was set back.
        Some(until) if until > now && until <= now + DAY * u32::from(TRIAL_DAYS + 1) => {
            Trial::Running { until }
        }
        Some(_) => Trial::Over,
        // Owners of Pro can find out this way whether Ultimate is worth the
        // difference to them.
        None if facts.trial_offered => Trial::Available { days: TRIAL_DAYS },
        None => Trial::Over,
    };
    let level = match trial {
        Trial::Running { .. } => Level::Ultimate,
        _ => owned,
    };
    State {
        level,
        owned,
        trial,
    }
}

static TRIAL_NOW: Mutex<Trial> = Mutex::new(Trial::Over);
static READY: AtomicBool = AtomicBool::new(!SELLS);

/// Whether launch requests can be routed with the local StoreKit result.
/// Fetching prices from Apple is independent and can take longer.
pub fn entitlements_ready() -> bool {
    READY.load(Ordering::Acquire)
}

/// The App Store answered, something was bought or refunded, or the trial ended.
fn changed(facts: &Facts) -> State {
    let state = decide(facts, SystemTime::now());
    *TRIAL_NOW.lock().unwrap_or_else(PoisonError::into_inner) = state.trial;
    let trial_until = match state.trial {
        Trial::Running { until } => Some(until),
        _ => None,
    };
    arcforge_core::level::set_store_access(state.owned, trial_until);
    READY.store(true, Ordering::Release);
    state
}

/// Whether everything can still be tried, as far as the App Store has said.
pub fn trial() -> Trial {
    *TRIAL_NOW.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Ask StoreKit what was bought, and follow each later purchase and refund. Call
/// it once, on the main thread, after the core has its first level.
pub fn start() {
    abi::start(&Offer::default());
}

/// Show the window with what each level has and costs. `wanted` is the level and
/// the format of a file that the present level does not open. The window then says
/// so and leads to that level.
pub fn show(wanted: Option<(Level, &str)>) {
    match wanted {
        Some((level, format)) => abi::show(number(level), &needs(format, level)),
        None => abi::show(-1, ""),
    }
}

/// "RAR archives open with ArcForge Pro".
fn needs(format: &str, level: Level) -> String {
    format!("{} open with {}", kinds(format), level.product())
}

/// The files of a format, from its name in the list of formats.
fn kinds(format: &str) -> String {
    let name = format.split(" (").next().unwrap_or(format);
    let last = name.rsplit(' ').next().unwrap_or(name);
    match name {
        "7z" | "RAR" => format!("{name} archives"),
        "DEB" | "RPM" | "PKG" => format!("{name} packages"),
        "DMG" => "DMG images".into(),
        "Mailbox" => "Mailboxes".into(),
        "Compiled HTML Help" => "CHM help files".into(),
        "OLE compound storage" => "OLE compound files".into(),
        "PAK and WAD of Quake and Doom" => "PAK and WAD files of Quake and Doom".into(),
        "PDF contents" => "The files inside of PDF documents".into(),
        "The Bat! message base" => "Message bases of The Bat!".into(),
        "TNEF winmail.dat" => "winmail.dat files".into(),
        "Windows Installer database or merge module" => "Windows Installer files".into(),
        "BinHex" | "MacBinary" | "AppleSingle" | "AppleDouble" | "Outlook PST" | "Outlook OST" => {
            format!("{name} files")
        }
        _ if last.ends_with('s') => name.into(),
        _ => match last.to_lowercase().as_str() {
            "archive" | "bundle" | "cabinet" | "catalog" | "container" | "disk" | "file"
            | "image" | "installer" | "map" | "message" | "sheet" | "stream" | "table"
            | "volume" => format!("{name}s"),
            _ => format!("{name} archives"),
        },
    }
}

/// What the Swift part has to know.
#[derive(Serialize)]
struct Offer {
    trial: &'static str,
    pro: &'static str,
    ultimate: &'static str,
    upgrade: &'static str,
    trial_days: u16,
}

impl Default for Offer {
    fn default() -> Self {
        Self {
            trial: TRIAL,
            pro: PRO,
            ultimate: ULTIMATE,
            upgrade: UPGRADE,
            trial_days: TRIAL_DAYS,
        }
    }
}

/// The one button that the window leads to: it has the accent color, and Return
/// presses it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Lead {
    Nothing,
    Trial,
    Buy(Level),
}

/// While the trial can start, it leads. The button of the alert that opens the
/// window says "Try Free" then, and Return must never buy something for somebody
/// who chose that. Without a trial the level that a file needs leads.
fn lead(level: Level, trial_can_start: bool, wanted: Option<Level>) -> Lead {
    match wanted {
        _ if trial_can_start => Lead::Trial,
        Some(wanted) if wanted > level => Lead::Buy(wanted),
        _ => Lead::Nothing,
    }
}

fn number(level: Level) -> i32 {
    match level {
        Level::Free => 0,
        Level::Pro => 1,
        Level::Ultimate => 2,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: i64 = 1_800_000_000_000;

    fn at(days: f64) -> SystemTime {
        let start = UNIX_EPOCH + Duration::from_millis(START as u64);
        if days < 0.0 {
            start - DAY.mul_f64(-days)
        } else {
            start + DAY.mul_f64(days)
        }
    }

    fn facts(products: &[&str]) -> Facts {
        let purchases = products.iter().map(|product| Purchase {
            product: (*product).into(),
            bought_at: START,
        });
        Facts {
            purchases: purchases.collect(),
            trial_offered: true,
        }
    }

    #[test]
    fn each_purchase_gives_its_level() {
        for (products, level) in [
            (&[][..], Level::Free),
            (&[PRO][..], Level::Pro),
            (&[ULTIMATE][..], Level::Ultimate),
            (&[PRO, UPGRADE][..], Level::Ultimate),
            (&[PRO, ULTIMATE][..], Level::Ultimate),
            // Pro was refunded. What is left was paid for, but not in full.
            (&[UPGRADE][..], Level::Pro),
            (&["com.stokaro.arcforge.later"][..], Level::Free),
        ] {
            let state = decide(&facts(products), at(1.0));
            assert_eq!((state.level, state.owned), (level, level), "{products:?}");
        }
    }

    #[test]
    fn the_trial_has_everything_for_its_days_and_then_what_was_bought() {
        let until = at(f64::from(TRIAL_DAYS));
        for (products, day, level, owned, trial) in [
            (
                &[TRIAL][..],
                0.0,
                Level::Ultimate,
                Level::Free,
                Trial::Running { until },
            ),
            (
                &[TRIAL][..],
                13.99,
                Level::Ultimate,
                Level::Free,
                Trial::Running { until },
            ),
            (&[TRIAL][..], 14.0, Level::Free, Level::Free, Trial::Over),
            // Buying Pro takes no day of the trial away.
            (
                &[TRIAL, PRO][..],
                3.0,
                Level::Ultimate,
                Level::Pro,
                Trial::Running { until },
            ),
            (&[TRIAL, PRO][..], 15.0, Level::Pro, Level::Pro, Trial::Over),
            (
                &[TRIAL, ULTIMATE][..],
                3.0,
                Level::Ultimate,
                Level::Ultimate,
                Trial::Over,
            ),
        ] {
            let state = decide(&facts(products), at(day));
            let expected = State {
                level,
                owned,
                trial,
            };
            assert_eq!(state, expected, "{products:?} on day {day}");
        }
    }

    #[test]
    fn the_trial_is_offered_once_and_only_when_the_app_store_has_it() {
        let state = decide(&facts(&[]), at(0.0));
        assert_eq!(state.trial, Trial::Available { days: TRIAL_DAYS });
        let silent = Facts::default();
        assert_eq!(decide(&silent, at(0.0)).trial, Trial::Over);
        // Once for owners of Pro as well, and never for those of Ultimate.
        let state = decide(&facts(&[PRO]), at(0.0));
        assert_eq!(state.trial, Trial::Available { days: TRIAL_DAYS });
        assert_eq!(state.level, Level::Pro);
        for products in [&[PRO, TRIAL][..], &[ULTIMATE][..], &[PRO, UPGRADE][..]] {
            let state = decide(&facts(products), at(20.0));
            assert_eq!(state.trial, Trial::Over, "{products:?}");
        }
    }

    /// A clock that was set back and a wrong number make no longer trial.
    #[test]
    fn a_trial_from_the_future_has_ended() {
        let bought = facts(&[TRIAL]);
        assert_eq!(decide(&bought, at(-0.5)).level, Level::Ultimate);
        assert_eq!(decide(&bought, at(-30.0)).trial, Trial::Over);
        for bought_at in [-1, i64::MIN, i64::MAX] {
            let facts = Facts {
                purchases: vec![Purchase {
                    product: TRIAL.into(),
                    bought_at,
                }],
                trial_offered: true,
            };
            assert_eq!(decide(&facts, at(0.0)).level, Level::Free, "{bought_at}");
        }
    }

    /// The local test store and the drafts for App Store Connect have the same
    /// products. The name of the trial has to say its days.
    #[test]
    fn the_products_are_the_same_everywhere() {
        let test: serde_json::Value =
            serde_json::from_str(include_str!("../test-store/HostTests/Store.storekit")).unwrap();
        let products = test["products"].as_array().unwrap();
        let ids: Vec<_> = products.iter().map(|one| &one["productID"]).collect();
        assert_eq!(ids, [TRIAL, PRO, ULTIMATE, UPGRADE]);
        assert!(products.iter().all(|one| one["type"] == "NonConsumable"));
        assert_eq!(products[0]["displayPrice"], "0.00");
        let name = format!("{TRIAL_DAYS}-day Trial");
        assert_eq!(products[0]["localizations"][0]["displayName"], *name);

        let listing = include_str!("../../../appstore/listing.json");
        for part in [TRIAL, PRO, ULTIMATE, UPGRADE, &name] {
            assert!(listing.contains(&format!("\"{part}\"")), "{part}");
        }
    }

    #[test]
    fn return_never_buys_while_the_trial_can_start() {
        let levels = || [None].into_iter().chain(Level::ALL.map(Some));
        for level in [Level::Free, Level::Pro] {
            for wanted in levels() {
                assert_eq!(
                    lead(level, true, wanted),
                    Lead::Trial,
                    "{level:?} {wanted:?}"
                );
            }
        }
        // The trial was used.
        for (level, wanted, leads) in [
            (Level::Free, Some(Level::Pro), Lead::Buy(Level::Pro)),
            (
                Level::Free,
                Some(Level::Ultimate),
                Lead::Buy(Level::Ultimate),
            ),
            (
                Level::Pro,
                Some(Level::Ultimate),
                Lead::Buy(Level::Ultimate),
            ),
            // It is there already, or the window was opened from the menu.
            (Level::Pro, Some(Level::Pro), Lead::Nothing),
            (Level::Ultimate, Some(Level::Pro), Lead::Nothing),
            (Level::Free, None, Lead::Nothing),
            (Level::Pro, None, Lead::Nothing),
        ] {
            assert_eq!(lead(level, false, wanted), leads, "{level:?} {wanted:?}");
        }
    }

    /// Read them all when a format is new: `cargo test -p arcforge-store-macos --
    /// --nocapture the_window_names`.
    #[test]
    fn the_window_names_what_the_file_is() {
        assert_eq!(
            needs("RAR", Level::Pro),
            "RAR archives open with ArcForge Pro"
        );
        for (format, wanted) in [
            ("7z", "7z archives"),
            ("gzip stream", "gzip streams"),
            ("ISO 9660 image", "ISO 9660 images"),
            ("DMG (UDIF)", "DMG images"),
            ("Microsoft Cabinet", "Microsoft Cabinets"),
            ("Apple Archive", "Apple Archives"),
            ("LHA archive", "LHA archives"),
            ("NTFS volume", "NTFS volumes"),
            ("Virtual hard disk", "Virtual hard disks"),
            ("Outlook PST (ANSI)", "Outlook PST files"),
            ("Intel HEX records", "Intel HEX records"),
            ("Valve VPK", "Valve VPK archives"),
        ] {
            assert_eq!(kinds(format), wanted);
        }
        for record in arcforge_core::archive::support::RECORDS {
            let text = needs(record.label, record.level);
            println!("{text}");
            let (subject, _) = text.split_once(" open with ").unwrap();
            assert!(
                subject.ends_with('s') || subject.ends_with("Doom") || subject.ends_with('!'),
                "{text}"
            );
        }
    }

    /// The Swift part writes this text.
    #[test]
    fn what_store_kit_says_is_read_as_it_is_written() {
        let facts: Facts = serde_json::from_str(
            r#"{"purchases":[{"product":"com.stokaro.arcforge.pro","bought_at":1800000000000}],"trial_offered":false}"#,
        )
        .unwrap();
        assert_eq!(decide(&facts, at(0.0)).owned, Level::Pro);
        assert!(serde_json::from_str::<Facts>(r#"{"purchases":[]}"#).is_err());
    }
}
