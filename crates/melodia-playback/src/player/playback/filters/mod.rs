//! A source's RBJ filter sets, mounted twice: for the headphone correction, then for the
//! equalizer, both after the input gains so the limiter catches their boosts.

pub(crate) mod direct_form;
pub(crate) mod response;
pub mod shared;
pub(crate) mod stage;
