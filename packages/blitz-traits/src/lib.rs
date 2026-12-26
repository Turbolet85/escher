#![cfg_attr(docsrs, feature(doc_cfg))]

//! Types and traits to enable interoperability between the other Blitz crates without
//! circular or unnecessary dependencies.

pub mod devtools;
pub mod events;
pub mod navigation;
pub mod net;
pub mod node_id;
pub mod shell;
pub mod time;

pub use events::{BlitzPointerId, Code, Key, Location, Modifiers, NamedKey, PointerId};
pub use node_id::NodeId;
pub use smol_str::SmolStr;
