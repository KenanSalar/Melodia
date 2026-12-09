//! Up to twenty RBJ filters per source, mounted twice: for the headphone correction, then for the
//! equalizer, both after the input gains so the limiter catches their boosts.

pub(crate) mod response;
pub mod shared;
pub(crate) mod stage;
