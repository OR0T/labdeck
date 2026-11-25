//! tmux identifiers as they arrive from the browser.
//!
//! They end up as arguments of tmux commands, so nothing but the exact
//! `%12`, `@3`, `$0` shapes is accepted.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize};

fn valid(text: &str, prefix: char) -> bool {
    let mut chars = text.chars();
    chars.next() == Some(prefix) && text.len() > 1 && text.len() <= 12 && chars.all(|c| c.is_ascii_digit())
}

macro_rules! id {
    ($name:ident, $prefix:literal) => {
        #[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
        #[serde(transparent)]
        pub struct $name(String);

        impl $name {
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl FromStr for $name {
            type Err = String;
            fn from_str(text: &str) -> Result<Self, Self::Err> {
                if valid(text, $prefix) {
                    Ok($name(text.to_string()))
                } else {
                    Err(format!("expected {} followed by digits", $prefix))
                }
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                String::deserialize(deserializer)?.parse().map_err(serde::de::Error::custom)
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }
    };
}

id!(PaneId, '%');
id!(WindowId, '@');
id!(SessionId, '$');
