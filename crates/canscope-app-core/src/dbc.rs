use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::ChartSignalRef;
use canscope_core::CanFrame;
use canscope_dbc::{Dbc, DbcError, DbcMessage, DecodedSignal, parse_dbc};
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DbcConflictPolicy {
    #[default]
    LastWins,
    FirstWins,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DbcResource {
    pub path: PathBuf,
    pub name: String,
    #[serde(default)]
    pub loaded: bool,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelBinding {
    pub bus_id: u8,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub dbc_paths: Vec<PathBuf>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DbcSignalGroup {
    pub bus_id: u8,
    pub dbc_name: String,
    pub message_name: String,
    pub sender: String,
    pub can_id: u32,
    pub is_extended: bool,
    pub signals: Vec<ChartSignalRef>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DbcNetworkSignal {
    pub name: String,
    pub start_bit: u16,
    pub bit_length: u8,
    pub unit: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DbcNetworkMessage {
    pub bus_id: u8,
    pub can_id: u32,
    pub is_extended: bool,
    pub name: String,
    pub dlc: u8,
    pub sender: String,
    pub signals: Vec<DbcNetworkSignal>,
}

impl ChannelBinding {
    pub fn new(bus_id: u8) -> Self {
        Self {
            bus_id,
            enabled: true,
            dbc_paths: Vec::new(),
        }
    }
}

#[derive(Debug, Error)]
pub enum DbcRegistryError {
    #[error(transparent)]
    Parse(#[from] DbcError),
    #[error("logical channel {0} is outside the supported range 0..16")]
    InvalidChannel(u8),
    #[error("DBC resource is not loaded: {0}")]
    ResourceNotLoaded(PathBuf),
    #[error("logical channel {0} still has DBC bindings")]
    ChannelHasBindings(u8),
}

#[derive(Clone, Debug, Default)]
pub struct DbcRegistry {
    pub resources: Vec<DbcResource>,
    pub channels: Vec<ChannelBinding>,
    pub conflict: DbcConflictPolicy,
    resources_by_path: HashMap<PathBuf, Dbc>,
    merged: HashMap<u8, Dbc>,
    pub revision: u64,
}

impl DbcRegistry {
    pub fn import(&mut self, path: impl AsRef<Path>) -> Result<&DbcResource, DbcRegistryError> {
        let path = canonical_or_original(path.as_ref());
        if self.resources_by_path.contains_key(&path) {
            return Ok(self
                .resources
                .iter()
                .find(|resource| resource.path == path)
                .expect("loaded DBC resources have a resource entry"));
        }

        let dbc = parse_dbc(&path)?;
        self.import_parsed(path, dbc)
    }

    pub fn import_parsed(
        &mut self,
        path: impl AsRef<Path>,
        dbc: Dbc,
    ) -> Result<&DbcResource, DbcRegistryError> {
        let path = canonical_or_original(path.as_ref());
        if self.resources_by_path.contains_key(&path) {
            return Ok(self
                .resources
                .iter()
                .find(|resource| resource.path == path)
                .expect("loaded DBC resources have a resource entry"));
        }

        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.display().to_string());
        self.resources.push(DbcResource {
            path: path.clone(),
            name,
            loaded: true,
            error: None,
        });
        self.resources_by_path.insert(path, dbc);
        self.rebuild()?;
        self.revision = self.revision.saturating_add(1);
        Ok(self.resources.last().expect("resource was just added"))
    }

    pub fn remove(&mut self, path: impl AsRef<Path>) {
        let path = canonical_or_original(path.as_ref());
        self.resources.retain(|resource| resource.path != path);
        self.resources_by_path.remove(&path);
        for channel in &mut self.channels {
            channel.dbc_paths.retain(|bound_path| bound_path != &path);
        }
        self.rebuild()
            .expect("remaining registered DBC resources are loaded");
        self.revision = self.revision.saturating_add(1);
    }

    pub fn set_channel_bindings(
        &mut self,
        bus_id: u8,
        enabled: bool,
        paths: Vec<PathBuf>,
    ) -> Result<(), DbcRegistryError> {
        validate_channel(bus_id)?;
        for path in &paths {
            let path = canonical_or_original(path);
            if !self.resources_by_path.contains_key(&path) {
                return Err(DbcRegistryError::ResourceNotLoaded(path));
            }
        }
        let paths = paths
            .into_iter()
            .map(|path| canonical_or_original(&path))
            .collect();
        if let Some(channel) = self
            .channels
            .iter_mut()
            .find(|channel| channel.bus_id == bus_id)
        {
            channel.enabled = enabled;
            channel.dbc_paths = paths;
        } else {
            self.channels.push(ChannelBinding {
                bus_id,
                enabled,
                dbc_paths: paths,
            });
            self.channels.sort_by_key(|channel| channel.bus_id);
        }
        self.rebuild()?;
        self.revision = self.revision.saturating_add(1);
        Ok(())
    }

    pub fn remove_channel(&mut self, bus_id: u8) -> Result<(), DbcRegistryError> {
        validate_channel(bus_id)?;
        if self
            .channels
            .iter()
            .find(|channel| channel.bus_id == bus_id)
            .is_some_and(|channel| !channel.dbc_paths.is_empty())
        {
            return Err(DbcRegistryError::ChannelHasBindings(bus_id));
        }
        let before = self.channels.len();
        self.channels.retain(|channel| channel.bus_id != bus_id);
        if self.channels.len() != before {
            self.rebuild()?;
            self.revision = self.revision.saturating_add(1);
        }
        Ok(())
    }

    pub fn set_conflict_policy(
        &mut self,
        policy: DbcConflictPolicy,
    ) -> Result<(), DbcRegistryError> {
        if self.conflict != policy {
            self.conflict = policy;
            self.rebuild()?;
            self.revision = self.revision.saturating_add(1);
        }
        Ok(())
    }

    pub fn decode_frame(
        &self,
        logical_bus_id: u8,
        frame: &CanFrame,
    ) -> Result<Option<Vec<DecodedSignal>>, DbcError> {
        let Some(channel) = self
            .channels
            .iter()
            .find(|channel| channel.bus_id == logical_bus_id && channel.enabled)
        else {
            return Ok(None);
        };
        if channel.dbc_paths.is_empty() {
            return Ok(None);
        }
        self.merged
            .get(&logical_bus_id)
            .map(|dbc| dbc.decode_frame(frame))
            .transpose()
    }

    pub fn message_name(&self, logical_bus_id: u8, can_id: u32, is_extended: bool) -> Option<&str> {
        self.merged
            .get(&logical_bus_id)?
            .messages
            .iter()
            .find(|message| message.can_id == can_id && message.is_extended == is_extended)
            .map(|message| message.name.as_str())
    }

    pub fn merged_dbcs(&self) -> HashMap<u8, Dbc> {
        self.merged.clone()
    }

    pub fn resource_messages(&self, path: impl AsRef<Path>) -> Option<&[DbcMessage]> {
        self.resources_by_path
            .get(&canonical_or_original(path.as_ref()))
            .map(|dbc| dbc.messages.as_slice())
    }

    pub fn resource_nodes(&self, path: impl AsRef<Path>) -> Option<&[String]> {
        self.resources_by_path
            .get(&canonical_or_original(path.as_ref()))
            .map(|dbc| dbc.nodes.as_slice())
    }

    pub fn chart_signals(&self, bus_id: u8) -> Vec<ChartSignalRef> {
        let Some(dbc) = self.merged.get(&bus_id) else {
            return Vec::new();
        };
        let mut signals = Vec::new();
        for message in &dbc.messages {
            for signal in &message.signals {
                let key = canscope_chartdata::SeriesKey {
                    bus_id,
                    can_id: message.can_id,
                    is_extended: message.is_extended,
                    signal_name: signal.name.clone().into_boxed_str(),
                };
                signals.push(ChartSignalRef {
                    key,
                    name: signal.name.clone(),
                    unit: signal.unit.clone(),
                    color: dbc_signal_color(signals.len()),
                });
            }
        }
        signals
    }

    pub fn bound_signal_groups(&self, bus_id: u8) -> Vec<DbcSignalGroup> {
        let Some(channel) = self
            .channels
            .iter()
            .find(|channel| channel.bus_id == bus_id && channel.enabled)
        else {
            return Vec::new();
        };
        let active_signals: HashMap<_, _> = self
            .chart_signals(bus_id)
            .into_iter()
            .map(|signal| (signal.key.clone(), signal))
            .collect();
        let mut paths: Vec<_> = channel.dbc_paths.iter().collect();
        if self.conflict == DbcConflictPolicy::LastWins {
            paths.reverse();
        }
        let mut seen = std::collections::BTreeSet::new();
        let mut groups = Vec::new();
        for path in paths {
            let Some(dbc) = self.resources_by_path.get(path) else {
                continue;
            };
            let dbc_name = self
                .resources
                .iter()
                .find(|resource| &resource.path == path)
                .map_or_else(
                    || path.display().to_string(),
                    |resource| resource.name.clone(),
                );
            for message in &dbc.messages {
                let signals = message
                    .signals
                    .iter()
                    .filter_map(|signal| {
                        let key = canscope_chartdata::SeriesKey {
                            bus_id,
                            can_id: message.can_id,
                            is_extended: message.is_extended,
                            signal_name: signal.name.clone().into_boxed_str(),
                        };
                        if !seen.insert(key.clone()) {
                            return None;
                        }
                        active_signals.get(&key).cloned()
                    })
                    .collect::<Vec<_>>();
                if !signals.is_empty() {
                    groups.push(DbcSignalGroup {
                        bus_id,
                        dbc_name: dbc_name.clone(),
                        message_name: message.name.clone(),
                        sender: message.sender.clone(),
                        can_id: message.can_id,
                        is_extended: message.is_extended,
                        signals,
                    });
                }
            }
        }
        if self.conflict == DbcConflictPolicy::LastWins {
            groups.reverse();
        }
        groups
    }

    pub fn network_messages(&self) -> Vec<DbcNetworkMessage> {
        let mut messages: Vec<_> = self
            .merged
            .iter()
            .flat_map(|(&bus_id, dbc)| {
                dbc.messages.iter().map(move |message| DbcNetworkMessage {
                    bus_id,
                    can_id: message.can_id,
                    is_extended: message.is_extended,
                    name: message.name.clone(),
                    dlc: message.dlc,
                    sender: message.sender.clone(),
                    signals: message
                        .signals
                        .iter()
                        .map(|signal| DbcNetworkSignal {
                            name: signal.name.clone(),
                            start_bit: signal.start_bit,
                            bit_length: signal.bit_length,
                            unit: signal.unit.clone(),
                        })
                        .collect(),
                })
            })
            .collect();
        messages.sort_by(|left, right| {
            left.bus_id
                .cmp(&right.bus_id)
                .then_with(|| left.sender.cmp(&right.sender))
                .then_with(|| left.name.cmp(&right.name))
                .then_with(|| left.can_id.cmp(&right.can_id))
                .then_with(|| left.is_extended.cmp(&right.is_extended))
        });
        messages
    }

    pub fn has_loaded_resource(&self, path: impl AsRef<Path>) -> bool {
        self.resources_by_path
            .contains_key(&canonical_or_original(path.as_ref()))
    }

    fn rebuild(&mut self) -> Result<(), DbcRegistryError> {
        let mut merged = HashMap::new();
        for channel in self.channels.iter().filter(|channel| channel.enabled) {
            validate_channel(channel.bus_id)?;
            let mut channel_dbc: Option<Dbc> = None;
            for path in &channel.dbc_paths {
                let dbc = self
                    .resources_by_path
                    .get(path)
                    .ok_or_else(|| DbcRegistryError::ResourceNotLoaded(path.clone()))?;
                if let Some(merged) = &mut channel_dbc {
                    merged.merge_messages(dbc, self.conflict == DbcConflictPolicy::LastWins);
                } else {
                    channel_dbc = Some(dbc.clone());
                }
            }
            if let Some(dbc) = channel_dbc {
                merged.insert(channel.bus_id, dbc);
            }
        }
        self.merged = merged;
        Ok(())
    }
}

fn default_true() -> bool {
    true
}

fn validate_channel(bus_id: u8) -> Result<(), DbcRegistryError> {
    if bus_id < 16 {
        Ok(())
    } else {
        Err(DbcRegistryError::InvalidChannel(bus_id))
    }
}

fn canonical_or_original(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

fn dbc_signal_color(index: usize) -> [u8; 4] {
    const COLORS: [[u8; 4]; 8] = [
        [72, 160, 220, 255],
        [238, 142, 70, 255],
        [126, 190, 105, 255],
        [206, 112, 149, 255],
        [161, 133, 220, 255],
        [221, 193, 81, 255],
        [83, 190, 178, 255],
        [225, 105, 89, 255],
    ];
    COLORS[index % COLORS.len()]
}

#[cfg(test)]
mod tests {
    use super::*;
    use canscope_core::CanFrame;
    use std::fs;

    fn temp_dbc(name: &str, content: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "canscope_app_core_{}_{}_{}.dbc",
            std::process::id(),
            name,
            std::thread::current().name().unwrap_or("test")
        ));
        fs::write(&path, content).unwrap();
        path
    }

    #[test]
    fn only_enabled_bound_channel_decodes() {
        let path = temp_dbc(
            "registry",
            "BO_ 256 Engine: 1 ECU\n SG_ Speed : 0|8@1+ (1,0) [0|255] \"km/h\" ECU\n",
        );
        let mut registry = DbcRegistry::default();
        registry.import(&path).unwrap();
        registry
            .set_channel_bindings(0, true, vec![path.clone()])
            .unwrap();
        let mut data = [0; 64];
        data[0] = 42;
        let frame = CanFrame {
            timestamp: 0.0,
            bus_id: 0,
            can_id: 256,
            is_extended: false,
            is_remote: false,
            is_fd: false,
            is_brs: false,
            is_error: false,
            is_tx: false,
            dlc: 1,
            data,
        };

        assert_eq!(
            registry.decode_frame(0, &frame).unwrap().unwrap()[0].physical_value,
            42.0
        );
        registry.remove(&path);
        assert!(registry.decode_frame(0, &frame).unwrap().is_none());
        fs::remove_file(path).ok();
    }

    #[test]
    fn parsed_resources_register_without_reparsing_or_duplicating() {
        let path = temp_dbc(
            "parsed_import",
            "BO_ 256 Engine: 1 ECU\n SG_ Speed : 0|8@1+ (1,0) [0|255] \"km/h\" ECU\n",
        );
        let parsed = parse_dbc(&path).unwrap();
        let mut registry = DbcRegistry::default();

        registry.import_parsed(&path, parsed.clone()).unwrap();
        registry.import_parsed(&path, parsed).unwrap();

        assert_eq!(registry.resources.len(), 1);
        assert!(registry.has_loaded_resource(&path));
        fs::remove_file(path).ok();
    }

    #[test]
    fn chart_signals_only_include_enabled_bound_resources() {
        let unbound_path = temp_dbc(
            "unbound",
            "BO_ 256 Engine: 1 ECU\n SG_ Speed : 0|8@1+ (1,0) [0|255] \"km/h\" ECU\n",
        );
        let bound_path = temp_dbc(
            "bound",
            "BO_ 512 Transmission: 1 ECU\n SG_ Gear : 0|8@1+ (1,0) [0|255] \"\" ECU\n",
        );
        let mut registry = DbcRegistry::default();
        registry.import(&unbound_path).unwrap();
        registry.import(&bound_path).unwrap();
        registry
            .set_channel_bindings(0, true, vec![bound_path.clone()])
            .unwrap();

        let signals = registry.chart_signals(0);
        assert_eq!(signals.len(), 1);
        assert_eq!(signals[0].name, "Gear");
        assert_eq!(signals[0].key.can_id, 0x200);
        assert!(registry.chart_signals(1).is_empty());

        registry
            .set_channel_bindings(0, false, vec![bound_path.clone()])
            .unwrap();
        assert!(registry.chart_signals(0).is_empty());
        fs::remove_file(unbound_path).ok();
        fs::remove_file(bound_path).ok();
    }

    #[test]
    fn network_messages_include_metadata_for_bound_dbc_messages_without_signals() {
        let bound_path = temp_dbc(
            "network_bound",
            "BO_ 256 Engine: 2 ECU\n SG_ Speed : 3|12@1+ (1,0) [0|4095] \"km/h\" ECU\nBO_ 512 Heartbeat: 1 ECU\n",
        );
        let unbound_path = temp_dbc(
            "network_unbound",
            "BO_ 768 Unbound: 1 ECU\n SG_ Ignored : 0|8@1+ (1,0) [0|255] \"\" ECU\n",
        );
        let mut registry = DbcRegistry::default();
        registry.import(&bound_path).unwrap();
        registry.import(&unbound_path).unwrap();
        registry
            .set_channel_bindings(2, true, vec![bound_path.clone()])
            .unwrap();

        let messages = registry.network_messages();

        assert_eq!(messages.len(), 2);
        assert_eq!(messages[0].bus_id, 2);
        assert_eq!(messages[0].name, "Engine");
        assert_eq!(messages[0].dlc, 2);
        assert_eq!(messages[0].sender, "ECU");
        assert_eq!(
            messages[0].signals,
            vec![DbcNetworkSignal {
                name: "Speed".into(),
                start_bit: 3,
                bit_length: 12,
                unit: "km/h".into(),
            }]
        );
        assert_eq!(messages[1].name, "Heartbeat");
        assert!(messages[1].signals.is_empty());

        fs::remove_file(bound_path).ok();
        fs::remove_file(unbound_path).ok();
    }

    #[test]
    fn channel_removal_requires_unbound_channel() {
        let path = temp_dbc(
            "remove_channel",
            "BO_ 256 Engine: 1 ECU\n SG_ Speed : 0|8@1+ (1,0) [0|255] \"km/h\" ECU\n",
        );
        let mut registry = DbcRegistry::default();
        registry.import(&path).unwrap();
        registry
            .set_channel_bindings(0, true, vec![path.clone()])
            .unwrap();

        assert!(matches!(
            registry.remove_channel(0),
            Err(DbcRegistryError::ChannelHasBindings(0))
        ));
        registry.set_channel_bindings(0, true, Vec::new()).unwrap();
        registry.remove_channel(0).unwrap();
        assert!(registry.channels.is_empty());
        fs::remove_file(path).ok();
    }

    #[test]
    fn bound_signal_groups_are_scoped_to_enabled_channel_resources() {
        let bound_path = temp_dbc(
            "group_bound",
            "BO_ 256 Engine: 1 ECU\n SG_ Speed : 0|8@1+ (1,0) [0|255] \"km/h\" ECU\n",
        );
        let unbound_path = temp_dbc(
            "group_unbound",
            "BO_ 512 Other: 1 ECU\n SG_ Gear : 0|8@1+ (1,0) [0|255] \"\" ECU\n",
        );
        let mut registry = DbcRegistry::default();
        registry.import(&bound_path).unwrap();
        registry.import(&unbound_path).unwrap();
        registry
            .set_channel_bindings(0, true, vec![bound_path.clone()])
            .unwrap();

        let groups = registry.bound_signal_groups(0);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].dbc_name, registry.resources[0].name);
        assert_eq!(groups[0].message_name, "Engine");
        assert_eq!(groups[0].signals[0].name, "Speed");
        assert!(registry.bound_signal_groups(1).is_empty());

        registry
            .set_channel_bindings(0, false, vec![bound_path.clone()])
            .unwrap();
        assert!(registry.bound_signal_groups(0).is_empty());
        fs::remove_file(bound_path).ok();
        fs::remove_file(unbound_path).ok();
    }

    #[test]
    fn resource_messages_are_available_without_channel_binding() {
        let path = temp_dbc(
            "resource_messages",
            "BU_: ECU\nBO_ 256 Engine: 1 ECU\n SG_ Speed : 0|8@1+ (1,0) [0|255] \"km/h\" ECU\n",
        );
        let mut registry = DbcRegistry::default();
        registry.import(&path).unwrap();

        let messages = registry.resource_messages(&path).unwrap();
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0].name, "Engine");
        assert_eq!(messages[0].signals[0].name, "Speed");
        assert_eq!(registry.resource_nodes(&path).unwrap(), ["ECU"]);
        assert!(registry.bound_signal_groups(0).is_empty());

        fs::remove_file(path).ok();
    }

    #[test]
    fn last_wins_signal_groups_use_the_winning_resource_for_duplicate_signals() {
        let first_path = temp_dbc(
            "conflict_first",
            "BO_ 256 Engine: 2 ECU\n SG_ Speed : 0|8@1+ (1,0) [0|255] \"km/h\" ECU\n SG_ Load : 8|8@1+ (1,0) [0|255] \"%\" ECU\n",
        );
        let last_path = temp_dbc(
            "conflict_last",
            "BO_ 256 Engine: 2 ECU\n SG_ Speed : 0|8@1+ (0.5,0) [0|127.5] \"mph\" ECU\n SG_ Load : 8|8@1+ (1,0) [0|255] \"%\" ECU\n",
        );
        let mut registry = DbcRegistry::default();
        registry.import(&first_path).unwrap();
        registry.import(&last_path).unwrap();
        registry
            .set_channel_bindings(0, true, vec![first_path.clone(), last_path.clone()])
            .unwrap();

        let groups = registry.bound_signal_groups(0);
        let speed_group = groups
            .iter()
            .find(|group| group.signals.iter().any(|signal| signal.name == "Speed"))
            .unwrap();

        assert_eq!(groups.len(), 1);
        assert_eq!(
            speed_group.dbc_name,
            last_path.file_name().unwrap().to_string_lossy()
        );
        assert_eq!(
            speed_group.signals[0].unit, "mph",
            "the displayed source should match the merged LastWins signal"
        );
        fs::remove_file(first_path).ok();
        fs::remove_file(last_path).ok();
    }
}
