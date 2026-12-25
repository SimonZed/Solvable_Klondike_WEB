//! What the game keeps between two visits, in the storage of the browser.
//!
//! Each subject has one key: the player's profile, the pool (deals won and deals
//! added by the player) and the game in progress. A value is JSON text with a
//! version number around it. One that cannot be read is copied under the same
//! key with `.bak` added, then ignored, so the next save does not destroy it.
//!
//! A browser may refuse to store anything, or run out of room. The game goes on,
//! and `take_failure` lets it tell the player once.
//!
//! A native build, used by the tests, only keeps the values in memory: it must
//! never touch the files of the desktop game.

use std::cell::Cell;

use serde::{de::DeserializeOwned, Deserialize, Serialize};

pub const PROFILE: &str = "solvable-klondike/profile";
pub const POOL: &str = "solvable-klondike/pool";
pub const GAME: &str = "solvable-klondike/game";

const VERSION: u32 = 1;

#[derive(Clone, Copy, PartialEq)]
enum Failure {
    None,
    New,
    Told,
}

thread_local! {
    static FAILURE: Cell<Failure> = const { Cell::new(Failure::None) };
}

#[derive(Serialize, Deserialize)]
struct Stored<T> {
    version: u32,
    data: T,
}

/// Read a value. Nothing when it is missing, unreadable or refused by `check`.
pub fn load<T: DeserializeOwned>(key: &str, check: impl Fn(&T) -> bool) -> Option<T> {
    let text = backend::read(key)?;
    let value = serde_json::from_str::<Stored<T>>(&text)
        .ok()
        .filter(|stored| stored.version == VERSION && check(&stored.data));
    if value.is_none() {
        backend::write(&format!("{key}.bak"), &text);
    }
    value.map(|stored| stored.data)
}

pub fn save<T: Serialize>(key: &str, data: &T) {
    let text = serde_json::to_string(&Stored { version: VERSION, data });
    let written = text.is_ok_and(|text| backend::write(key, &text));
    if !written && FAILURE.get() == Failure::None {
        FAILURE.set(Failure::New);
    }
}

pub fn remove(key: &str) {
    backend::remove(key);
}

/// True once, after the first value that could not be stored.
pub fn take_failure() -> bool {
    let new = FAILURE.get() == Failure::New;
    if new {
        FAILURE.set(Failure::Told);
    }
    new
}

#[cfg(target_arch = "wasm32")]
mod backend {
    fn storage() -> Option<web_sys::Storage> {
        web_sys::window()?.local_storage().ok()?
    }

    pub fn read(key: &str) -> Option<String> {
        storage()?.get_item(key).ok()?
    }

    pub fn write(key: &str, text: &str) -> bool {
        storage().is_some_and(|storage| storage.set_item(key, text).is_ok())
    }

    pub fn remove(key: &str) {
        if let Some(storage) = storage() {
            let _ = storage.remove_item(key);
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod backend {
    use std::cell::RefCell;
    use std::collections::HashMap;

    thread_local! {
        static VALUES: RefCell<HashMap<String, String>> = RefCell::default();
    }

    pub fn read(key: &str) -> Option<String> {
        VALUES.with_borrow(|values| values.get(key).cloned())
    }

    pub fn write(key: &str, text: &str) -> bool {
        VALUES.with_borrow_mut(|values| values.insert(key.into(), text.into()));
        true
    }

    pub fn remove(key: &str) {
        VALUES.with_borrow_mut(|values| values.remove(key));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_comes_back_and_a_bad_one_is_set_aside() {
        save("a", &vec![1, 2, 3]);
        assert_eq!(load("a", |_: &Vec<i32>| true), Some(vec![1, 2, 3]));
        assert_eq!(load("missing", |_: &Vec<i32>| true), None);
        assert!(backend::read("a.bak").is_none());

        assert_eq!(load("a", |list: &Vec<i32>| list.is_empty()), None);
        assert_eq!(backend::read("a.bak"), backend::read("a"));

        backend::write("b", "{\"version\":99,\"data\":[]}");
        assert_eq!(load("b", |_: &Vec<i32>| true), None);
        assert!(backend::read("b.bak").is_some());

        remove("a");
        assert_eq!(load("a", |_: &Vec<i32>| true), None);
        assert!(!take_failure());
    }
}
