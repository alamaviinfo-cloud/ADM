//! The closed box that the code of add-ons runs in.
//!
//! ADM starts itself a second time for each add-on that runs. That process locks itself out of the
//! system, reads the add-on's code from ADM and runs it in an engine that knows only the language.
//! Whatever the code wants from outside, it asks ADM for, line by line ([`proto`]).

pub mod child;
pub mod engine;
mod html;
pub mod lock;
pub mod proto;
pub mod sandbox;
pub mod start;
