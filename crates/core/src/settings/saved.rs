//! Named things the user saves in the settings: filters (#47) and presets
//! (#48).
//!
//! A list is a JSON array of objects with an `id`, a `name` and a `value`.
//! The name is for people and can change; the ID stays, so other settings
//! can refer to an item. An item this version cannot read, such as a filter
//! from a newer ArcForge, stays in the file as it is. It is listed with the
//! reason and can be renamed or removed, not used.

use std::fmt;

use serde_json::{Map, Value};

use super::Settings;

/// Most items of one list.
pub const MAX_SAVED_ITEMS: usize = 100;
/// Longest name, in bytes.
pub const MAX_SAVED_NAME_BYTES: usize = 200;

const ID: &str = "id";
const NAME: &str = "name";
const VALUE: &str = "value";

/// What a list holds.
pub trait SavedValue: Sized + Clone {
    /// The key of the list in the settings file.
    const KEY: &'static str;
    /// Read the value, or say why it cannot be used.
    fn read(value: &Value) -> Result<Self, String>;
    fn write(&self) -> Value;
    /// The items ArcForge brings: an ID that never changes, a name and a
    /// value. They are the list until the user changes it.
    fn shipped() -> Vec<(&'static str, &'static str, Self)> {
        Vec::new()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Saved<T> {
    pub id: String,
    pub name: String,
    /// The value, or why this version cannot use it.
    pub value: Result<T, String>,
    /// The item as the file has it, with what this version does not know.
    raw: Map<String, Value>,
}

impl<T> Saved<T> {
    /// The value as the file has it, also one this version cannot read. A
    /// new item has none before it was saved.
    pub fn stored_value(&self) -> Option<&Value> {
        self.raw.get(VALUE)
    }

    /// What the item has in the file beside its ID, name and value. It is
    /// from a newer ArcForge, and stays there when the list is saved.
    pub fn unknown_fields(&self) -> impl Iterator<Item = &str> {
        self.raw
            .keys()
            .map(String::as_str)
            .filter(|key| ![ID, NAME, VALUE].contains(key))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SavedList<T> {
    items: Vec<Saved<T>>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SavedError {
    NameEmpty,
    NameTooLong,
    /// Another item has the name, perhaps in other letter case.
    NameTaken,
    TooMany,
    /// The item is gone, such as one removed in another window.
    NotFound,
    /// The Drop Bar shows as many presets as it can.
    DropBarFull,
}

impl fmt::Display for SavedError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NameEmpty => f.write_str("Enter a name."),
            Self::NameTooLong => f.write_str("This name is too long."),
            Self::NameTaken => f.write_str("This name is in use. Choose another one."),
            Self::TooMany => write!(
                f,
                "No more than {MAX_SAVED_ITEMS} can be saved. Remove one first."
            ),
            Self::NotFound => f.write_str("It was removed."),
            Self::DropBarFull => write!(
                f,
                "The Drop Bar has room for {} presets. Take one out first.",
                super::presets::DROP_BAR_LIMIT
            ),
        }
    }
}

impl std::error::Error for SavedError {}

/// `name` as it is saved: one line, because menus and lists show it.
fn one_line(name: &str) -> String {
    name.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn same_name(first: &str, second: &str) -> bool {
    first.to_lowercase() == second.to_lowercase()
}

impl<T: SavedValue> SavedList<T> {
    fn shipped() -> Self {
        Self {
            items: T::shipped()
                .into_iter()
                .map(|(id, name, value)| Self::item(id.into(), name.into(), value))
                .collect(),
        }
    }

    fn read(list: &[Value]) -> Self {
        let mut items: Vec<Saved<T>> = Vec::new();
        for (position, item) in list.iter().enumerate() {
            // Something that is no item keeps its content as the value.
            let raw = item
                .as_object()
                .cloned()
                .unwrap_or_else(|| Map::from_iter([(VALUE.to_owned(), item.clone())]));
            let text = |key: &str| raw.get(key).and_then(Value::as_str);
            let id = text(ID)
                .filter(|id| !items.iter().any(|item| item.id == *id))
                .map_or_else(|| format!("item-{}", position + 1), str::to_owned);
            items.push(Saved {
                id,
                name: text(NAME).unwrap_or("Unnamed").to_owned(),
                value: raw
                    .get(VALUE)
                    .map_or_else(|| Err("This item has no value.".to_owned()), T::read),
                raw,
            });
        }
        Self { items }
    }

    fn write(&self) -> Value {
        Value::Array(
            self.items
                .iter()
                .map(|item| {
                    let mut raw = item.raw.clone();
                    raw.insert(ID.into(), Value::from(item.id.clone()));
                    raw.insert(NAME.into(), Value::from(item.name.clone()));
                    // A value this version cannot read stays as it is.
                    if let Ok(value) = &item.value {
                        raw.insert(VALUE.into(), value.write());
                    }
                    Value::Object(raw)
                })
                .collect(),
        )
    }

    fn item(id: String, name: String, value: T) -> Saved<T> {
        Saved {
            id,
            name,
            value: Ok(value),
            raw: Map::new(),
        }
    }

    pub fn items(&self) -> &[Saved<T>] {
        &self.items
    }

    pub fn get(&self, id: &str) -> Option<&Saved<T>> {
        self.items.iter().find(|item| item.id == id)
    }

    /// The item with `name`, in any letter case.
    pub fn named(&self, name: &str) -> Option<&Saved<T>> {
        self.items.iter().find(|item| same_name(&item.name, name))
    }

    /// Save `value` under a new name at the end of the list, and return the
    /// ID it got.
    pub fn add(&mut self, name: &str, value: T) -> Result<String, SavedError> {
        let name = self.checked_name(name, None)?;
        if self.items.len() >= MAX_SAVED_ITEMS {
            return Err(SavedError::TooMany);
        }
        let id = self.new_id();
        self.items.push(Self::item(id.clone(), name, value));
        Ok(id)
    }

    pub fn rename(&mut self, id: &str, name: &str) -> Result<(), SavedError> {
        let name = self.checked_name(name, Some(id))?;
        self.find(id)?.name = name;
        Ok(())
    }

    pub fn replace(&mut self, id: &str, value: T) -> Result<(), SavedError> {
        self.find(id)?.value = Ok(value);
        Ok(())
    }

    /// Put `item` in the place of the one with its ID. A new one goes after
    /// the item `after`, or to the end. The desktop changes its own list
    /// first and then the one in the file, where another window or the
    /// command line may have taken the name meanwhile: the item then gets a
    /// free one.
    pub fn put(&mut self, mut item: Saved<T>, after: Option<&str>) -> Result<(), SavedError> {
        if self.checked_name(&item.name, Some(&item.id)) == Err(SavedError::NameTaken) {
            item.name = self.free_name(&item.name);
        }
        match self.items.iter().position(|old| old.id == item.id) {
            Some(position) => self.items[position] = item,
            None if self.items.len() >= MAX_SAVED_ITEMS => return Err(SavedError::TooMany),
            None => {
                let place = after
                    .and_then(|after| self.items.iter().position(|old| old.id == after))
                    .map_or(self.items.len(), |position| position + 1);
                self.items.insert(place, item);
            }
        }
        Ok(())
    }

    /// Copy an item under a free name, after the original.
    pub fn duplicate(&mut self, id: &str) -> Result<String, SavedError> {
        if self.items.len() >= MAX_SAVED_ITEMS {
            return Err(SavedError::TooMany);
        }
        let position = self
            .items
            .iter()
            .position(|item| item.id == id)
            .ok_or(SavedError::NotFound)?;
        let mut copy = self.items[position].clone();
        copy.name = self.free_name(&format!("{} copy", copy.name));
        copy.id = self.new_id();
        let id = copy.id.clone();
        self.items.insert(position + 1, copy);
        Ok(id)
    }

    /// Whether the item was there.
    pub fn remove(&mut self, id: &str) -> bool {
        let before = self.items.len();
        self.items.retain(|item| item.id != id);
        self.items.len() != before
    }

    /// `base`, or with the first number that makes it free: "Logs 2".
    pub fn free_name(&self, base: &str) -> String {
        let base = one_line(base);
        // A collision on the original name still needs a number when
        // making room for the suffix cuts off the end of that name.
        #[cfg(target_os = "macos")]
        let taken = base.len() > MAX_SAVED_NAME_BYTES - 8 && self.named(&base).is_some();
        let mut end = base.len().min(MAX_SAVED_NAME_BYTES - 8);
        while !base.is_char_boundary(end) {
            end -= 1;
        }
        let base = base[..end].trim();
        let plain = std::iter::once(base.to_owned());
        #[cfg(target_os = "macos")]
        let plain = plain.filter(|_| !taken);
        plain
            .chain((2..).map(|number| format!("{base} {number}")))
            .find(|name| self.named(name).is_none())
            .expect("a list is finite")
    }

    fn find(&mut self, id: &str) -> Result<&mut Saved<T>, SavedError> {
        self.items
            .iter_mut()
            .find(|item| item.id == id)
            .ok_or(SavedError::NotFound)
    }

    fn checked_name(&self, name: &str, own: Option<&str>) -> Result<String, SavedError> {
        let name = one_line(name);
        if name.is_empty() {
            return Err(SavedError::NameEmpty);
        }
        if name.len() > MAX_SAVED_NAME_BYTES {
            return Err(SavedError::NameTooLong);
        }
        if self
            .items
            .iter()
            .any(|item| Some(item.id.as_str()) != own && same_name(&item.name, &name))
        {
            return Err(SavedError::NameTaken);
        }
        Ok(name)
    }

    /// An ID no item of the list has. It need not be a secret.
    fn new_id(&self) -> String {
        let mut random = [0_u8; 8];
        // Without random bytes the number after it still makes it unique.
        let _ = getrandom::fill(&mut random);
        let base = super::hex_encode(&random);
        std::iter::once(base.clone())
            .chain((2..).map(|number| format!("{base}-{number}")))
            .find(|id| self.get(id).is_none())
            .expect("a list is finite")
    }
}

impl Settings {
    /// The saved items of one kind; those ArcForge brings while the user has
    /// not changed the list.
    pub fn saved<T: SavedValue>(&self) -> SavedList<T> {
        match self.values.get(T::KEY).and_then(Value::as_array) {
            Some(list) => SavedList::read(list),
            None => SavedList::shipped(),
        }
    }

    /// Save the list, the shipped items in it included. From now on it is
    /// the user's, also when it is empty.
    pub fn set_saved<T: SavedValue>(&mut self, list: &SavedList<T>) {
        self.values.insert(T::KEY.into(), list.write());
    }
}
