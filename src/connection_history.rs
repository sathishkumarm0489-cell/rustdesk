//! Connection History Module
//! 
//! Provides quick access to recent and favorite connections with
//! persistent storage and connection statistics.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{BufReader, BufWriter};
use std::path::PathBuf;
use std::sync::{Arc, RwLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use hbb_common::{log, ResultType, bail};
use serde::{Deserialize, Serialize};

/// Maximum number of history entries to keep
const MAX_HISTORY_ENTRIES: usize = 100;

/// Connection history entry
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConnectionHistoryEntry {
    /// Peer ID
    pub peer_id: String,
    /// Peer display name / alias
    pub peer_name: String,
    /// Peer platform (Windows, Linux, macOS, etc.)
    pub platform: String,
    /// Last connection timestamp (Unix)
    pub last_connected: u64,
    /// First connection timestamp (Unix)
    pub first_connected: u64,
    /// Total connection count
    pub connection_count: u32,
    /// Total connection time in seconds
    pub total_time_secs: u64,
    /// Whether this is a favorite
    pub favorite: bool,
    /// Custom tags for organization
    pub tags: Vec<String>,
    /// Custom notes
    pub notes: String,
    /// Last connection duration in seconds
    pub last_duration_secs: u64,
    /// Average connection duration in seconds
    pub avg_duration_secs: u64,
}

impl ConnectionHistoryEntry {
    /// Creates a new history entry
    pub fn new(peer_id: &str, peer_name: &str) -> Self {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();

        Self {
            peer_id: peer_id.to_string(),
            peer_name: peer_name.to_string(),
            platform: String::new(),
            last_connected: now,
            first_connected: now,
            connection_count: 0,
            total_time_secs: 0,
            favorite: false,
            tags: Vec::new(),
            notes: String::new(),
            last_duration_secs: 0,
            avg_duration_secs: 0,
        }
    }

    /// Updates entry after a successful connection
    pub fn record_connection(&mut self, duration_secs: u64) {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();

        self.last_connected = now;
        self.connection_count += 1;
        self.total_time_secs += duration_secs;
        self.last_duration_secs = duration_secs;
        self.avg_duration_secs = self.total_time_secs / self.connection_count as u64;
    }

    /// Gets time since last connection
    pub fn time_since_last_connection(&self) -> Duration {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        Duration::from_secs(now.saturating_sub(self.last_connected))
    }

    /// Formats last connected as human-readable string
    pub fn last_connected_display(&self) -> String {
        let elapsed = self.time_since_last_connection();
        let secs = elapsed.as_secs();

        if secs < 60 {
            "Just now".to_string()
        } else if secs < 3600 {
            format!("{} minutes ago", secs / 60)
        } else if secs < 86400 {
            format!("{} hours ago", secs / 3600)
        } else if secs < 604800 {
            format!("{} days ago", secs / 86400)
        } else {
            format!("{} weeks ago", secs / 604800)
        }
    }
}

/// Connection history storage format
#[derive(Debug, Clone, Serialize, Deserialize)]
struct HistoryStorage {
    version: String,
    entries: Vec<ConnectionHistoryEntry>,
}

/// Connection history manager
pub struct ConnectionHistory {
    /// History entries indexed by peer ID
    entries: HashMap<String, ConnectionHistoryEntry>,
    /// Maximum entries to keep
    max_entries: usize,
    /// Storage file path
    storage_path: PathBuf,
    /// Whether changes need to be saved
    dirty: bool,
}

impl ConnectionHistory {
    /// Creates a new ConnectionHistory instance
    pub fn new(max_entries: usize) -> Self {
        let storage_path = Self::default_storage_path();
        Self {
            entries: HashMap::new(),
            max_entries,
            storage_path,
            dirty: false,
        }
    }

    /// Gets the default storage path
    fn default_storage_path() -> PathBuf {
        // Use RustDesk config directory
        let config_dir = if cfg!(target_os = "windows") {
            dirs::config_dir()
                .unwrap_or_else(|| PathBuf::from("."))
                .join("RustDesk")
        } else {
            dirs::home_dir()
                .unwrap_or_else(|| PathBuf::from("."))
                .join(".config")
                .join("rustdesk")
        };
        config_dir.join("connection_history.json")
    }

    /// Loads history from storage
    pub fn load() -> ResultType<Self> {
        let storage_path = Self::default_storage_path();
        
        if !storage_path.exists() {
            log::info!("No existing connection history found, starting fresh");
            return Ok(Self::new(MAX_HISTORY_ENTRIES));
        }

        let file = File::open(&storage_path)?;
        let reader = BufReader::new(file);
        let storage: HistoryStorage = serde_json::from_reader(reader)?;

        let mut history = Self::new(MAX_HISTORY_ENTRIES);
        for entry in storage.entries {
            history.entries.insert(entry.peer_id.clone(), entry);
        }

        log::info!("Loaded {} connection history entries", history.entries.len());
        Ok(history)
    }

    /// Saves history to storage
    pub fn save(&mut self) -> ResultType<()> {
        if !self.dirty {
            return Ok(());
        }

        // Ensure parent directory exists
        if let Some(parent) = self.storage_path.parent() {
            fs::create_dir_all(parent)?;
        }

        let storage = HistoryStorage {
            version: "1.0".to_string(),
            entries: self.entries.values().cloned().collect(),
        };

        let file = File::create(&self.storage_path)?;
        let writer = BufWriter::new(file);
        serde_json::to_writer_pretty(writer, &storage)?;

        self.dirty = false;
        log::debug!("Saved {} connection history entries", self.entries.len());
        Ok(())
    }

    /// Records a new connection
    pub fn add_connection(&mut self, peer_id: &str, peer_name: &str, duration_secs: u64) {
        let entry = self.entries
            .entry(peer_id.to_string())
            .or_insert_with(|| ConnectionHistoryEntry::new(peer_id, peer_name));

        entry.peer_name = peer_name.to_string(); // Update name in case it changed
        entry.record_connection(duration_secs);
        self.dirty = true;

        // Trim old entries if over limit
        self.trim_old_entries();
    }

    /// Updates peer platform info
    pub fn update_platform(&mut self, peer_id: &str, platform: &str) {
        if let Some(entry) = self.entries.get_mut(peer_id) {
            entry.platform = platform.to_string();
            self.dirty = true;
        }
    }

    /// Gets recent connections, sorted by last connected time
    pub fn get_recent(&self, limit: usize) -> Vec<&ConnectionHistoryEntry> {
        let mut entries: Vec<_> = self.entries.values().collect();
        entries.sort_by(|a, b| b.last_connected.cmp(&a.last_connected));
        entries.truncate(limit);
        entries
    }

    /// Gets most frequently connected peers
    pub fn get_frequent(&self, limit: usize) -> Vec<&ConnectionHistoryEntry> {
        let mut entries: Vec<_> = self.entries.values().collect();
        entries.sort_by(|a, b| b.connection_count.cmp(&a.connection_count));
        entries.truncate(limit);
        entries
    }

    /// Gets favorite connections
    pub fn get_favorites(&self) -> Vec<&ConnectionHistoryEntry> {
        self.entries
            .values()
            .filter(|e| e.favorite)
            .collect()
    }

    /// Toggles favorite status
    pub fn toggle_favorite(&mut self, peer_id: &str) -> bool {
        if let Some(entry) = self.entries.get_mut(peer_id) {
            entry.favorite = !entry.favorite;
            self.dirty = true;
            entry.favorite
        } else {
            false
        }
    }

    /// Gets connections by tag
    pub fn get_by_tag(&self, tag: &str) -> Vec<&ConnectionHistoryEntry> {
        self.entries
            .values()
            .filter(|e| e.tags.iter().any(|t| t == tag))
            .collect()
    }

    /// Adds a tag to a connection
    pub fn add_tag(&mut self, peer_id: &str, tag: &str) -> bool {
        if let Some(entry) = self.entries.get_mut(peer_id) {
            if !entry.tags.contains(&tag.to_string()) {
                entry.tags.push(tag.to_string());
                self.dirty = true;
                return true;
            }
        }
        false
    }

    /// Removes a tag from a connection
    pub fn remove_tag(&mut self, peer_id: &str, tag: &str) -> bool {
        if let Some(entry) = self.entries.get_mut(peer_id) {
            let original_len = entry.tags.len();
            entry.tags.retain(|t| t != tag);
            if entry.tags.len() != original_len {
                self.dirty = true;
                return true;
            }
        }
        false
    }

    /// Sets notes for a connection
    pub fn set_notes(&mut self, peer_id: &str, notes: &str) -> bool {
        if let Some(entry) = self.entries.get_mut(peer_id) {
            entry.notes = notes.to_string();
            self.dirty = true;
            true
        } else {
            false
        }
    }

    /// Gets all unique tags
    pub fn get_all_tags(&self) -> Vec<String> {
        let mut tags: Vec<String> = self.entries
            .values()
            .flat_map(|e| e.tags.clone())
            .collect();
        tags.sort();
        tags.dedup();
        tags
    }

    /// Searches history by peer ID or name
    pub fn search(&self, query: &str) -> Vec<&ConnectionHistoryEntry> {
        let query_lower = query.to_lowercase();
        self.entries
            .values()
            .filter(|e| {
                e.peer_id.to_lowercase().contains(&query_lower) ||
                e.peer_name.to_lowercase().contains(&query_lower)
            })
            .collect()
    }

    /// Gets a specific entry by peer ID
    pub fn get(&self, peer_id: &str) -> Option<&ConnectionHistoryEntry> {
        self.entries.get(peer_id)
    }

    /// Removes a specific entry
    pub fn remove(&mut self, peer_id: &str) -> bool {
        if self.entries.remove(peer_id).is_some() {
            self.dirty = true;
            true
        } else {
            false
        }
    }

    /// Clears all history
    pub fn clear(&mut self) {
        self.entries.clear();
        self.dirty = true;
    }

    /// Gets total number of entries
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Checks if history is empty
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Gets connection statistics summary
    pub fn get_statistics(&self) -> HistoryStatistics {
        let total_connections: u32 = self.entries.values()
            .map(|e| e.connection_count)
            .sum();
        let total_time: u64 = self.entries.values()
            .map(|e| e.total_time_secs)
            .sum();

        HistoryStatistics {
            total_peers: self.entries.len(),
            total_connections,
            total_time_secs: total_time,
            favorites_count: self.entries.values().filter(|e| e.favorite).count(),
        }
    }

    /// Trims old entries to stay within max limit
    fn trim_old_entries(&mut self) {
        if self.entries.len() <= self.max_entries {
            return;
        }

        // Get non-favorite entries sorted by last connection
        let mut removable: Vec<_> = self.entries
            .iter()
            .filter(|(_, e)| !e.favorite)
            .map(|(k, e)| (k.clone(), e.last_connected))
            .collect();
        
        removable.sort_by(|a, b| a.1.cmp(&b.1)); // Oldest first

        // Remove oldest entries until within limit
        let to_remove = self.entries.len() - self.max_entries;
        for (peer_id, _) in removable.iter().take(to_remove) {
            self.entries.remove(peer_id);
        }
        
        self.dirty = true;
    }
}

/// History statistics summary
#[derive(Debug, Clone)]
pub struct HistoryStatistics {
    /// Total unique peers
    pub total_peers: usize,
    /// Total connections made
    pub total_connections: u32,
    /// Total connection time in seconds
    pub total_time_secs: u64,
    /// Number of favorite peers
    pub favorites_count: usize,
}

impl HistoryStatistics {
    /// Formats total time as human-readable string
    pub fn total_time_display(&self) -> String {
        let hours = self.total_time_secs / 3600;
        let minutes = (self.total_time_secs % 3600) / 60;
        format!("{}h {}m", hours, minutes)
    }
}

lazy_static::lazy_static! {
    /// Global connection history instance
    pub static ref CONNECTION_HISTORY: Arc<RwLock<ConnectionHistory>> = {
        Arc::new(RwLock::new(
            ConnectionHistory::load().unwrap_or_else(|e| {
                log::warn!("Failed to load connection history: {}, using empty history", e);
                ConnectionHistory::new(MAX_HISTORY_ENTRIES)
            })
        ))
    };
}

// Convenience functions

/// Records a connection to history
pub fn record_connection(peer_id: &str, peer_name: &str, duration_secs: u64) {
    if let Ok(mut history) = CONNECTION_HISTORY.write() {
        history.add_connection(peer_id, peer_name, duration_secs);
        let _ = history.save();
    }
}

/// Gets recent connections
pub fn get_recent_connections(limit: usize) -> Vec<ConnectionHistoryEntry> {
    CONNECTION_HISTORY.read()
        .map(|h| h.get_recent(limit).into_iter().cloned().collect())
        .unwrap_or_default()
}

/// Gets favorite connections
pub fn get_favorites() -> Vec<ConnectionHistoryEntry> {
    CONNECTION_HISTORY.read()
        .map(|h| h.get_favorites().into_iter().cloned().collect())
        .unwrap_or_default()
}

/// Toggles favorite status
pub fn toggle_favorite(peer_id: &str) -> bool {
    if let Ok(mut history) = CONNECTION_HISTORY.write() {
        let result = history.toggle_favorite(peer_id);
        let _ = history.save();
        result
    } else {
        false
    }
}

/// Searches connection history
pub fn search_history(query: &str) -> Vec<ConnectionHistoryEntry> {
    CONNECTION_HISTORY.read()
        .map(|h| h.search(query).into_iter().cloned().collect())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_connection_history_entry_new() {
        let entry = ConnectionHistoryEntry::new("abc123", "Test Peer");
        assert_eq!(entry.peer_id, "abc123");
        assert_eq!(entry.peer_name, "Test Peer");
        assert_eq!(entry.connection_count, 0);
        assert!(!entry.favorite);
    }

    #[test]
    fn test_record_connection() {
        let mut entry = ConnectionHistoryEntry::new("abc123", "Test Peer");
        entry.record_connection(300);
        assert_eq!(entry.connection_count, 1);
        assert_eq!(entry.total_time_secs, 300);
        assert_eq!(entry.avg_duration_secs, 300);

        entry.record_connection(600);
        assert_eq!(entry.connection_count, 2);
        assert_eq!(entry.total_time_secs, 900);
        assert_eq!(entry.avg_duration_secs, 450);
    }

    #[test]
    fn test_connection_history() {
        let mut history = ConnectionHistory::new(10);
        
        history.add_connection("peer1", "Peer 1", 100);
        history.add_connection("peer2", "Peer 2", 200);
        
        assert_eq!(history.len(), 2);
        assert!(history.get("peer1").is_some());
        
        let recent = history.get_recent(5);
        assert_eq!(recent.len(), 2);
    }

    #[test]
    fn test_favorites() {
        let mut history = ConnectionHistory::new(10);
        history.add_connection("peer1", "Peer 1", 100);
        
        assert!(!history.get("peer1").unwrap().favorite);
        history.toggle_favorite("peer1");
        assert!(history.get("peer1").unwrap().favorite);
        
        let favorites = history.get_favorites();
        assert_eq!(favorites.len(), 1);
    }
}
