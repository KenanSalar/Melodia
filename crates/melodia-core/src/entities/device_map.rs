//! What each output device keeps for itself, System default counting as one device.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Keyed by the device the output is aimed at, `None` naming System default.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct DeviceMap<T> {
    /// Its own field rather than a key in `devices`, which no device id can then collide with.
    pub system_default: Option<T>,
    /// By `OutputDevice::id`.
    pub devices: BTreeMap<String, T>,
}

// By hand: the derive would ask `T: Default` of a map that starts empty whatever it holds.
impl<T> Default for DeviceMap<T> {
    fn default() -> Self {
        Self { system_default: None, devices: BTreeMap::new() }
    }
}

impl<T> DeviceMap<T> {
    pub fn for_device(&self, device: Option<&str>) -> Option<&T> {
        match device {
            Some(id) => self.devices.get(id),
            None => self.system_default.as_ref(),
        }
    }

    pub fn insert(&mut self, device: Option<String>, value: T) {
        match device {
            Some(id) => {
                self.devices.insert(id, value);
            }
            None => self.system_default = Some(value),
        }
    }

    pub fn remove(&mut self, device: Option<&str>) -> Option<T> {
        match device {
            Some(id) => self.devices.remove(id),
            None => self.system_default.take(),
        }
    }

    /// Moves the entry of the device `from` to the device `to`, over any `to` held. Where `from`
    /// has none, `to` keeps its own, so a move made twice changes nothing the second time.
    pub fn rekey(&mut self, from: &str, to: &str) {
        if let Some(entry) = self.devices.remove(from) {
            self.devices.insert(to.to_owned(), entry);
        }
    }

    pub fn get_or_insert_default(&mut self, device: Option<String>) -> &mut T
    where
        T: Default,
    {
        self.get_or_insert_with(device, T::default)
    }

    pub fn get_or_insert_with(
        &mut self,
        device: Option<String>,
        value: impl FnOnce() -> T,
    ) -> &mut T {
        match device {
            Some(id) => self.devices.entry(id).or_insert_with(value),
            None => self.system_default.get_or_insert_with(value),
        }
    }
}

#[cfg(test)]
#[path = "tests/device_map_tests.rs"]
mod tests;
