//! The keys a `press` names: one per name of the schema's key table, plus any single non-control
//! Unicode character.

use crate::schema::KEY_NAMES;

/// A key a `press` names: one per name of [`KEY_NAMES`], in its order, or a single non-control
/// Unicode character.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    /// `tab`
    Tab,
    /// `enter`
    Enter,
    /// `escape`
    Escape,
    /// `backspace`
    Backspace,
    /// `delete`
    Delete,
    /// `space`
    Space,
    /// `arrow-up`
    ArrowUp,
    /// `arrow-down`
    ArrowDown,
    /// `arrow-left`
    ArrowLeft,
    /// `arrow-right`
    ArrowRight,
    /// `home`
    Home,
    /// `end`
    End,
    /// A single non-control Unicode scalar value.
    Character(char),
}

impl Key {
    /// Every named key, in the order of [`KEY_NAMES`].
    pub const ALL: [Key; 12] = [
        Key::Tab,
        Key::Enter,
        Key::Escape,
        Key::Backspace,
        Key::Delete,
        Key::Space,
        Key::ArrowUp,
        Key::ArrowDown,
        Key::ArrowLeft,
        Key::ArrowRight,
        Key::Home,
        Key::End,
    ];

    /// The key's name in [`KEY_NAMES`], or `None` for [`Key::Character`].
    pub const fn name(self) -> Option<&'static str> {
        match self {
            Key::Tab => Some("tab"),
            Key::Enter => Some("enter"),
            Key::Escape => Some("escape"),
            Key::Backspace => Some("backspace"),
            Key::Delete => Some("delete"),
            Key::Space => Some("space"),
            Key::ArrowUp => Some("arrow-up"),
            Key::ArrowDown => Some("arrow-down"),
            Key::ArrowLeft => Some("arrow-left"),
            Key::ArrowRight => Some("arrow-right"),
            Key::Home => Some("home"),
            Key::End => Some("end"),
            Key::Character(_) => None,
        }
    }

    /// The key `name` names — either an exact entry of [`KEY_NAMES`] or a single non-control
    /// Unicode scalar value — or `None`.
    pub fn from_name(name: &str) -> Option<Key> {
        if let Some(named) = KEY_NAMES
            .into_iter()
            .zip(Key::ALL)
            .find_map(|(listed, key)| (listed == name).then_some(key))
        {
            return Some(named);
        }
        let mut chars = name.chars();
        let ch = chars.next()?;
        (chars.next().is_none() && !ch.is_control()).then_some(Key::Character(ch))
    }
}
