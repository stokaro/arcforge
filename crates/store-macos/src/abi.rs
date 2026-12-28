//! The calls between the two parts: the only unsafe code of the crate.
//! `include/arcforge_store.h` declares them for Swift.

#[cfg(all(target_os = "macos", arcforge_variant = "app-store"))]
use std::ffi::CString;
use std::ffi::{CStr, c_char};
use std::time::UNIX_EPOCH;

use arcforge_core::Level;

use crate::{Facts, Lead, Offer, State, Trial};

/// `struct arcforge_store_state`.
#[repr(C)]
pub struct StoreState {
    level: i32,
    owned: i32,
    trial: i32,
    trial_until: i64,
}

impl From<State> for StoreState {
    fn from(state: State) -> Self {
        let (trial, trial_until) = match state.trial {
            Trial::Over => (0, 0),
            Trial::Available { .. } => (1, 0),
            Trial::Running { until } => {
                let until = until.duration_since(UNIX_EPOCH).unwrap_or_default();
                (2, i64::try_from(until.as_millis()).unwrap_or(i64::MAX))
            }
        };
        Self {
            level: crate::number(state.level),
            owned: crate::number(state.owned),
            trial,
            trial_until,
        }
    }
}

/// What StoreKit says now. The answer goes into `state`.
///
/// # Safety
///
/// `facts` is NULL or a NUL-terminated buffer that stays readable for the call,
/// and `state` is NULL or a place for one `struct arcforge_store_state`.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arcforge_store_changed(facts: *const c_char, state: *mut StoreState) {
    if facts.is_null() || state.is_null() {
        return;
    }
    // SAFETY: a NUL-terminated buffer, as the caller guarantees.
    let facts = unsafe { CStr::from_ptr(facts) };
    // Without an answer that can be read nobody loses or gets a level.
    let Ok(facts) = serde_json::from_slice::<Facts>(facts.to_bytes()) else {
        return;
    };
    let now = StoreState::from(crate::changed(&facts));
    // SAFETY: a place for one state, as the caller guarantees.
    unsafe { state.write(now) };
}

/// The button that the window leads to: -1 for none, 0 for the trial, and the number
/// of a level for buying it. `wanted` is the number of a level, or another number.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn arcforge_store_lead(level: i32, trial_can_start: bool, wanted: i32) -> i32 {
    let named = |number| {
        Level::ALL
            .into_iter()
            .find(|level| crate::number(*level) == number)
    };
    match crate::lead(
        named(level).unwrap_or(Level::Free),
        trial_can_start,
        named(wanted),
    ) {
        Lead::Nothing => -1,
        Lead::Trial => 0,
        Lead::Buy(level) => crate::number(level),
    }
}

#[cfg(all(target_os = "macos", arcforge_variant = "app-store"))]
#[allow(unsafe_code)]
mod swift {
    use super::c_char;

    // SAFETY: swift/Store.swift defines both with these types and copies the text
    // before it returns.
    unsafe extern "C" {
        pub fn arcforge_store_start(offer: *const c_char);
        pub fn arcforge_store_show(wanted: i32, reason: *const c_char);
    }
}

#[cfg(all(target_os = "macos", arcforge_variant = "app-store"))]
#[allow(unsafe_code)]
pub fn start(offer: &Offer) {
    let text = serde_json::to_string(offer)
        .ok()
        .and_then(|text| CString::new(text).ok());
    if let Some(text) = text {
        // SAFETY: a NUL-terminated buffer that lives through the call.
        unsafe { swift::arcforge_store_start(text.as_ptr()) };
    }
}

#[cfg(all(target_os = "macos", arcforge_variant = "app-store"))]
#[allow(unsafe_code)]
pub fn show(wanted: i32, reason: &str) {
    if let Ok(reason) = CString::new(reason) {
        // SAFETY: a NUL-terminated buffer that lives through the call.
        unsafe { swift::arcforge_store_show(wanted, reason.as_ptr()) };
    }
}

#[cfg(not(all(target_os = "macos", arcforge_variant = "app-store")))]
pub fn start(_: &Offer) {}

#[cfg(not(all(target_os = "macos", arcforge_variant = "app-store")))]
pub fn show(_: i32, _: &str) {}
