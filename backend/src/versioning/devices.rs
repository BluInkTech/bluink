// SPDX-License-Identifier: MPL-2.0
//! Local device identity and display preferences, shared by all projects.

use std::{collections::BTreeMap, fs, path::Path};

use serde::{Deserialize, Serialize};

use super::{
    History, Result, failure,
    model::{DeviceLabel, DeviceLabels, DeviceLabelsRequest, NameDeviceRequest},
};
use crate::store::io;

#[derive(Deserialize, Serialize)]
struct Config {
    id: String,
    #[serde(default)]
    remote_ids: Vec<String>,
    #[serde(default)]
    names: BTreeMap<String, String>,
}

fn uuid(value: &str) -> Result<String> {
    crate::domain::project::identity::ItemId::try_from(value)?;
    Ok(value.to_ascii_lowercase())
}

impl Config {
    fn labels(&self) -> Result<DeviceLabels> {
        let mut devices = vec![DeviceLabel {
            id: self.id.clone(),
            name: self.names.get(&self.id).cloned(),
            number: None,
        }];
        for (index, id) in self.remote_ids.iter().enumerate() {
            devices.push(DeviceLabel {
                id: id.clone(),
                name: self.names.get(id).cloned(),
                number: Some(u32::try_from(index + 1).map_err(|_| failure("Too many devices"))?),
            });
        }
        Ok(DeviceLabels {
            current_id: self.id.clone(),
            devices,
        })
    }
}

fn with_config<T>(
    user_directory: &Path,
    change: impl FnOnce(&mut Config) -> Result<(T, bool)>,
) -> Result<T> {
    let _lock = io::lock_file(&user_directory.join("device.lock"))
        .map_err(|error| failure(format!("{error:#}")))?;
    let path = user_directory.join("device.json");
    let (mut config, new) = match fs::read(&path) {
        Ok(bytes) => (serde_json::from_slice::<Config>(&bytes)?, false),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => (
            Config {
                id: uuid::Uuid::now_v7().to_string(),
                remote_ids: Vec::new(),
                names: BTreeMap::new(),
            },
            true,
        ),
        Err(error) => return Err(error.into()),
    };
    config.id = uuid(&config.id)?;
    let (value, changed) = change(&mut config)?;
    if new || changed {
        io::write_json_atomic(&path, &config).map_err(|error| failure(format!("{error:#}")))?;
    }
    Ok(value)
}

impl History {
    fn with_device_config<T>(
        &self,
        change: impl FnOnce(&mut Config) -> Result<(T, bool)>,
    ) -> Result<T> {
        with_config(&self.user_directory, change)
    }

    pub(crate) fn device_id(&self) -> Result<String> {
        if let Some(id) = self.device_id.get() {
            return Ok(id.clone());
        }
        let id = self.with_device_config(|config| Ok((config.id.clone(), false)))?;
        let _ = self.device_id.set(id.clone());
        Ok(id)
    }

    pub(crate) fn device_labels(&self, request: &DeviceLabelsRequest) -> Result<DeviceLabels> {
        if request.observed.len() > 512 {
            return Err(failure("Too many device IDs"));
        }
        let ids = request
            .observed
            .iter()
            .map(|id| uuid(id))
            .collect::<Result<Vec<_>>>()?;
        self.with_device_config(move |config| {
            let before = config.remote_ids.len();
            for id in ids {
                if id != config.id && !config.remote_ids.contains(&id) {
                    config.remote_ids.push(id);
                }
            }
            Ok((config.labels()?, before != config.remote_ids.len()))
        })
    }

    pub(crate) fn name_device(&self, request: &NameDeviceRequest) -> Result<DeviceLabels> {
        let id = uuid(&request.id)?;
        let name = request.name.trim();
        if name.chars().count() > 120 || name.chars().any(char::is_control) {
            return Err(failure(
                "Use a device name of up to 120 characters without control characters",
            ));
        }
        self.with_device_config(|config| {
            if id != config.id && !config.remote_ids.contains(&id) {
                return Err(failure("Unknown device"));
            }
            if name.is_empty() {
                config.names.remove(&id);
            } else {
                config.names.insert(id, name.to_owned());
            }
            Ok((config.labels()?, true))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aliases_keep_their_numbers_across_renames_and_reopen() {
        let root = tempfile::tempdir().unwrap();
        let user = root.path().to_str().unwrap();
        let first = "00000000-0000-7000-8000-000000000001".to_owned();
        let second = "00000000-0000-7000-8000-000000000002".to_owned();
        let history = History::register(root.path(), Some(user)).unwrap();
        let current = history.device_id().unwrap();
        let enrolled = history
            .device_labels(&DeviceLabelsRequest {
                observed: vec![
                    current.clone(),
                    first.clone(),
                    second.clone(),
                    first.clone(),
                ],
            })
            .unwrap();
        assert_eq!(enrolled.devices[0].number, None);
        assert_eq!(enrolled.devices[1].number, Some(1));
        assert_eq!(enrolled.devices[2].number, Some(2));
        history
            .name_device(&NameDeviceRequest {
                id: second.clone(),
                name: " Office PC ".into(),
            })
            .unwrap();
        drop(history);

        let history = History::register(root.path(), Some(user)).unwrap();
        let labels = history
            .device_labels(&DeviceLabelsRequest {
                observed: vec![second.clone()],
            })
            .unwrap();
        assert_eq!(labels.current_id, current);
        assert_eq!(labels.devices[1].id, first);
        assert_eq!(labels.devices[2].number, Some(2));
        assert_eq!(labels.devices[2].name.as_deref(), Some("Office PC"));
        let cleared = history
            .name_device(&NameDeviceRequest {
                id: second,
                name: String::new(),
            })
            .unwrap();
        assert_eq!(cleared.devices[2].name, None);
        assert_eq!(cleared.devices[2].number, Some(2));
    }
}
