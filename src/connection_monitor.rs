//! Connection Quality Monitor Module
//! 
//! Provides real-time connection quality monitoring with metrics for
//! latency, bandwidth, packet loss, and overall connection quality assessment.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use hbb_common::{log, ResultType};

/// Maximum number of samples to keep for rolling averages
const MAX_SAMPLES: usize = 100;

/// Connection quality levels based on metrics
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectionQuality {
    /// Excellent: <50ms latency, >5Mbps bandwidth, <1% packet loss
    Excellent,
    /// Good: <100ms latency, >2Mbps bandwidth, <3% packet loss
    Good,
    /// Fair: <200ms latency, >1Mbps bandwidth, <5% packet loss
    Fair,
    /// Poor: >200ms latency or <1Mbps bandwidth or >5% packet loss
    Poor,
    /// Unknown: Not enough data to determine quality
    Unknown,
}

impl ConnectionQuality {
    /// Returns a human-readable description of the quality level
    pub fn description(&self) -> &'static str {
        match self {
            ConnectionQuality::Excellent => "Excellent - Optimal for high-quality streaming",
            ConnectionQuality::Good => "Good - Suitable for most remote desktop tasks",
            ConnectionQuality::Fair => "Fair - May experience occasional lag",
            ConnectionQuality::Poor => "Poor - Connection issues detected",
            ConnectionQuality::Unknown => "Unknown - Gathering metrics...",
        }
    }

    /// Returns a numeric score (0-100) for the quality level
    pub fn score(&self) -> u8 {
        match self {
            ConnectionQuality::Excellent => 100,
            ConnectionQuality::Good => 75,
            ConnectionQuality::Fair => 50,
            ConnectionQuality::Poor => 25,
            ConnectionQuality::Unknown => 0,
        }
    }
}

/// Connection metrics snapshot
#[derive(Debug, Clone)]
pub struct ConnectionMetrics {
    /// Current latency in milliseconds
    pub latency_ms: u64,
    /// Average latency over sample window
    pub avg_latency_ms: u64,
    /// Minimum latency observed
    pub min_latency_ms: u64,
    /// Maximum latency observed
    pub max_latency_ms: u64,
    /// Estimated bandwidth in kilobits per second
    pub bandwidth_kbps: u64,
    /// Packet loss percentage (0.0 - 100.0)
    pub packet_loss_percent: f32,
    /// Overall connection quality assessment
    pub connection_quality: ConnectionQuality,
    /// Jitter (latency variance) in milliseconds
    pub jitter_ms: u64,
    /// Timestamp when metrics were captured
    pub timestamp: Instant,
}

impl Default for ConnectionMetrics {
    fn default() -> Self {
        Self {
            latency_ms: 0,
            avg_latency_ms: 0,
            min_latency_ms: u64::MAX,
            max_latency_ms: 0,
            bandwidth_kbps: 0,
            packet_loss_percent: 0.0,
            connection_quality: ConnectionQuality::Unknown,
            jitter_ms: 0,
            timestamp: Instant::now(),
        }
    }
}

/// Latency sample with timestamp
#[derive(Debug, Clone)]
struct LatencySample {
    latency_ms: u64,
    timestamp: Instant,
}

/// Packet tracking for loss calculation
#[derive(Debug, Clone)]
struct PacketStats {
    sent: u64,
    received: u64,
    last_reset: Instant,
}

/// Connection Monitor for tracking real-time connection quality
pub struct ConnectionMonitor {
    /// Rolling window of latency samples
    latency_samples: VecDeque<LatencySample>,
    /// Packet statistics for loss calculation
    packet_stats: PacketStats,
    /// Bandwidth estimation in kbps
    estimated_bandwidth: u64,
    /// Data transferred for bandwidth calculation
    bytes_transferred: u64,
    /// Time of last bandwidth calculation
    last_bandwidth_calc: Instant,
    /// Whether monitoring is active
    is_active: bool,
    /// Session start time
    session_start: Instant,
}

impl ConnectionMonitor {
    /// Creates a new ConnectionMonitor instance
    pub fn new() -> Self {
        let now = Instant::now();
        Self {
            latency_samples: VecDeque::with_capacity(MAX_SAMPLES),
            packet_stats: PacketStats {
                sent: 0,
                received: 0,
                last_reset: now,
            },
            estimated_bandwidth: 0,
            bytes_transferred: 0,
            last_bandwidth_calc: now,
            is_active: false,
            session_start: now,
        }
    }

    /// Starts monitoring the connection
    pub fn start(&mut self) {
        self.is_active = true;
        self.session_start = Instant::now();
        self.reset_stats();
        log::info!("Connection monitoring started");
    }

    /// Stops monitoring the connection
    pub fn stop(&mut self) {
        self.is_active = false;
        log::info!("Connection monitoring stopped");
    }

    /// Returns whether monitoring is currently active
    pub fn is_monitoring(&self) -> bool {
        self.is_active
    }

    /// Resets all collected statistics
    pub fn reset_stats(&mut self) {
        self.latency_samples.clear();
        self.packet_stats = PacketStats {
            sent: 0,
            received: 0,
            last_reset: Instant::now(),
        };
        self.bytes_transferred = 0;
        self.last_bandwidth_calc = Instant::now();
    }

    /// Records a latency measurement
    pub fn record_latency(&mut self, latency_ms: u64) {
        if !self.is_active {
            return;
        }

        let sample = LatencySample {
            latency_ms,
            timestamp: Instant::now(),
        };

        if self.latency_samples.len() >= MAX_SAMPLES {
            self.latency_samples.pop_front();
        }
        self.latency_samples.push_back(sample);
    }

    /// Records a packet sent
    pub fn record_packet_sent(&mut self) {
        if self.is_active {
            self.packet_stats.sent += 1;
        }
    }

    /// Records a packet received
    pub fn record_packet_received(&mut self) {
        if self.is_active {
            self.packet_stats.received += 1;
        }
    }

    /// Records bytes transferred for bandwidth calculation
    pub fn record_bytes_transferred(&mut self, bytes: u64) {
        if self.is_active {
            self.bytes_transferred += bytes;
        }
    }

    /// Calculates current latency metrics
    fn calculate_latency_metrics(&self) -> (u64, u64, u64, u64, u64) {
        if self.latency_samples.is_empty() {
            return (0, 0, 0, 0, 0);
        }

        let current = self.latency_samples.back().map(|s| s.latency_ms).unwrap_or(0);
        
        let sum: u64 = self.latency_samples.iter().map(|s| s.latency_ms).sum();
        let avg = sum / self.latency_samples.len() as u64;
        
        let min = self.latency_samples.iter().map(|s| s.latency_ms).min().unwrap_or(0);
        let max = self.latency_samples.iter().map(|s| s.latency_ms).max().unwrap_or(0);

        // Calculate jitter (average deviation from mean)
        let variance: u64 = self.latency_samples
            .iter()
            .map(|s| {
                let diff = if s.latency_ms > avg {
                    s.latency_ms - avg
                } else {
                    avg - s.latency_ms
                };
                diff
            })
            .sum::<u64>() / self.latency_samples.len() as u64;

        (current, avg, min, max, variance)
    }

    /// Calculates current bandwidth estimate
    fn calculate_bandwidth(&mut self) -> u64 {
        let elapsed = self.last_bandwidth_calc.elapsed();
        if elapsed.as_secs() > 0 {
            // Calculate kbps: (bytes * 8) / (seconds * 1000)
            let kbps = (self.bytes_transferred * 8) / (elapsed.as_secs() * 1000);
            self.estimated_bandwidth = kbps;
            self.bytes_transferred = 0;
            self.last_bandwidth_calc = Instant::now();
        }
        self.estimated_bandwidth
    }

    /// Calculates packet loss percentage
    fn calculate_packet_loss(&self) -> f32 {
        if self.packet_stats.sent == 0 {
            return 0.0;
        }
        let lost = self.packet_stats.sent.saturating_sub(self.packet_stats.received);
        (lost as f32 / self.packet_stats.sent as f32) * 100.0
    }

    /// Determines connection quality based on current metrics
    fn determine_quality(&self, latency: u64, bandwidth: u64, packet_loss: f32) -> ConnectionQuality {
        if self.latency_samples.len() < 5 {
            return ConnectionQuality::Unknown;
        }

        // Excellent: <50ms, >5Mbps (5000kbps), <1% loss
        if latency < 50 && bandwidth > 5000 && packet_loss < 1.0 {
            return ConnectionQuality::Excellent;
        }

        // Good: <100ms, >2Mbps (2000kbps), <3% loss
        if latency < 100 && bandwidth > 2000 && packet_loss < 3.0 {
            return ConnectionQuality::Good;
        }

        // Fair: <200ms, >1Mbps (1000kbps), <5% loss
        if latency < 200 && bandwidth > 1000 && packet_loss < 5.0 {
            return ConnectionQuality::Fair;
        }

        ConnectionQuality::Poor
    }

    /// Gets current connection metrics snapshot
    pub fn get_metrics(&mut self) -> ConnectionMetrics {
        let (current_latency, avg_latency, min_latency, max_latency, jitter) = 
            self.calculate_latency_metrics();
        let bandwidth = self.calculate_bandwidth();
        let packet_loss = self.calculate_packet_loss();
        let quality = self.determine_quality(avg_latency, bandwidth, packet_loss);

        ConnectionMetrics {
            latency_ms: current_latency,
            avg_latency_ms: avg_latency,
            min_latency_ms: if min_latency == u64::MAX { 0 } else { min_latency },
            max_latency_ms: max_latency,
            bandwidth_kbps: bandwidth,
            packet_loss_percent: packet_loss,
            connection_quality: quality,
            jitter_ms: jitter,
            timestamp: Instant::now(),
        }
    }

    /// Gets session duration
    pub fn get_session_duration(&self) -> Duration {
        self.session_start.elapsed()
    }

    /// Returns a formatted string with connection quality summary
    pub fn get_quality_summary(&mut self) -> String {
        let metrics = self.get_metrics();
        format!(
            "Quality: {} | Latency: {}ms (avg: {}ms) | Bandwidth: {} kbps | Packet Loss: {:.1}%",
            metrics.connection_quality.description(),
            metrics.latency_ms,
            metrics.avg_latency_ms,
            metrics.bandwidth_kbps,
            metrics.packet_loss_percent
        )
    }
}

impl Default for ConnectionMonitor {
    fn default() -> Self {
        Self::new()
    }
}

lazy_static::lazy_static! {
    /// Global connection monitor instance
    pub static ref CONNECTION_MONITOR: Arc<Mutex<ConnectionMonitor>> = 
        Arc::new(Mutex::new(ConnectionMonitor::new()));
}

// Convenience functions for global monitor access

/// Starts the global connection monitor
pub fn start_monitoring() {
    if let Ok(mut monitor) = CONNECTION_MONITOR.lock() {
        monitor.start();
    }
}

/// Stops the global connection monitor
pub fn stop_monitoring() {
    if let Ok(mut monitor) = CONNECTION_MONITOR.lock() {
        monitor.stop();
    }
}

/// Records a latency sample to the global monitor
pub fn record_latency(latency_ms: u64) {
    if let Ok(mut monitor) = CONNECTION_MONITOR.lock() {
        monitor.record_latency(latency_ms);
    }
}

/// Records bytes transferred to the global monitor
pub fn record_bytes(bytes: u64) {
    if let Ok(mut monitor) = CONNECTION_MONITOR.lock() {
        monitor.record_bytes_transferred(bytes);
    }
}

/// Gets current metrics from the global monitor
pub fn get_current_metrics() -> Option<ConnectionMetrics> {
    CONNECTION_MONITOR.lock().ok().map(|mut m| m.get_metrics())
}

/// Gets connection quality from the global monitor
pub fn get_connection_quality() -> ConnectionQuality {
    CONNECTION_MONITOR
        .lock()
        .ok()
        .map(|mut m| m.get_metrics().connection_quality)
        .unwrap_or(ConnectionQuality::Unknown)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_connection_monitor_new() {
        let monitor = ConnectionMonitor::new();
        assert!(!monitor.is_monitoring());
    }

    #[test]
    fn test_start_stop_monitoring() {
        let mut monitor = ConnectionMonitor::new();
        monitor.start();
        assert!(monitor.is_monitoring());
        monitor.stop();
        assert!(!monitor.is_monitoring());
    }

    #[test]
    fn test_record_latency() {
        let mut monitor = ConnectionMonitor::new();
        monitor.start();
        
        for i in 0..10 {
            monitor.record_latency(50 + i);
        }
        
        let metrics = monitor.get_metrics();
        assert!(metrics.avg_latency_ms > 0);
    }

    #[test]
    fn test_connection_quality_score() {
        assert_eq!(ConnectionQuality::Excellent.score(), 100);
        assert_eq!(ConnectionQuality::Good.score(), 75);
        assert_eq!(ConnectionQuality::Fair.score(), 50);
        assert_eq!(ConnectionQuality::Poor.score(), 25);
        assert_eq!(ConnectionQuality::Unknown.score(), 0);
    }
}
