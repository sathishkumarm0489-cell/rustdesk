//! Network Diagnostics Module
//! 
//! Provides built-in network diagnostic utilities to help troubleshoot
//! connectivity issues with RustDesk remote desktop connections.

use std::collections::HashMap;
use std::net::{SocketAddr, TcpStream, ToSocketAddrs, UdpSocket};
use std::sync::Arc;
use std::time::{Duration, Instant};
use hbb_common::{log, ResultType, config::Config};

/// Default timeout for network tests
const DEFAULT_TIMEOUT: Duration = Duration::from_secs(5);

/// Diagnostic test result
#[derive(Debug, Clone)]
pub struct DiagnosticResult {
    /// Name of the test
    pub test_name: String,
    /// Whether the test passed
    pub passed: bool,
    /// Detailed result message
    pub details: String,
    /// Time taken to run the test
    pub duration_ms: u64,
    /// Suggestions for fixing issues
    pub suggestions: Vec<String>,
}

impl DiagnosticResult {
    /// Creates a successful test result
    pub fn success(test_name: &str, details: &str, duration_ms: u64) -> Self {
        Self {
            test_name: test_name.to_string(),
            passed: true,
            details: details.to_string(),
            duration_ms,
            suggestions: Vec::new(),
        }
    }

    /// Creates a failed test result with suggestions
    pub fn failure(test_name: &str, details: &str, duration_ms: u64, suggestions: Vec<&str>) -> Self {
        Self {
            test_name: test_name.to_string(),
            passed: false,
            details: details.to_string(),
            duration_ms,
            suggestions: suggestions.into_iter().map(String::from).collect(),
        }
    }

    /// Returns a summary string
    pub fn summary(&self) -> String {
        let status = if self.passed { "✓ PASS" } else { "✗ FAIL" };
        format!("[{}] {} ({}ms): {}", status, self.test_name, self.duration_ms, self.details)
    }
}

/// Diagnostic report containing all test results
#[derive(Debug, Clone)]
pub struct DiagnosticReport {
    /// All test results
    pub results: Vec<DiagnosticResult>,
    /// Total time taken
    pub total_duration_ms: u64,
    /// Timestamp when report was generated
    pub timestamp: u64,
}

impl DiagnosticReport {
    /// Gets count of passed tests
    pub fn passed_count(&self) -> usize {
        self.results.iter().filter(|r| r.passed).count()
    }

    /// Gets count of failed tests
    pub fn failed_count(&self) -> usize {
        self.results.iter().filter(|r| !r.passed).count()
    }

    /// Returns overall status
    pub fn all_passed(&self) -> bool {
        self.results.iter().all(|r| r.passed)
    }

    /// Gets all suggestions from failed tests
    pub fn get_all_suggestions(&self) -> Vec<String> {
        self.results
            .iter()
            .filter(|r| !r.passed)
            .flat_map(|r| r.suggestions.clone())
            .collect()
    }

    /// Generates a formatted report string
    pub fn format_report(&self) -> String {
        let mut report = String::new();
        report.push_str("=== RustDesk Network Diagnostics Report ===\n\n");
        
        for result in &self.results {
            report.push_str(&result.summary());
            report.push('\n');
            if !result.passed && !result.suggestions.is_empty() {
                report.push_str("  Suggestions:\n");
                for suggestion in &result.suggestions {
                    report.push_str(&format!("    - {}\n", suggestion));
                }
            }
        }

        report.push_str(&format!(
            "\nSummary: {}/{} tests passed in {}ms\n",
            self.passed_count(),
            self.results.len(),
            self.total_duration_ms
        ));

        if !self.all_passed() {
            report.push_str("\nRecommendations:\n");
            for suggestion in self.get_all_suggestions() {
                report.push_str(&format!("• {}\n", suggestion));
            }
        }

        report
    }
}

/// Network Diagnostics utility
pub struct NetworkDiagnostics;

impl NetworkDiagnostics {
    /// Runs all diagnostic tests and returns a report
    pub fn run_all_tests() -> DiagnosticReport {
        let start = Instant::now();
        let mut results = Vec::new();

        results.push(Self::test_internet_connectivity());
        results.push(Self::test_dns_resolution());
        results.push(Self::test_rendezvous_server());
        results.push(Self::test_relay_server());
        results.push(Self::test_local_ports());
        results.push(Self::test_udp_connectivity());

        let total_duration = start.elapsed().as_millis() as u64;
        let timestamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();

        DiagnosticReport {
            results,
            total_duration_ms: total_duration,
            timestamp,
        }
    }

    /// Tests basic internet connectivity
    pub fn test_internet_connectivity() -> DiagnosticResult {
        let start = Instant::now();
        let test_hosts = [
            ("8.8.8.8", 53),      // Google DNS
            ("1.1.1.1", 53),      // Cloudflare DNS
            ("208.67.222.222", 53), // OpenDNS
        ];

        for (host, port) in test_hosts {
            let addr = format!("{}:{}", host, port);
            if let Ok(_) = TcpStream::connect_timeout(
                &addr.parse().unwrap(),
                Duration::from_secs(3)
            ) {
                return DiagnosticResult::success(
                    "Internet Connectivity",
                    &format!("Successfully connected to {}", host),
                    start.elapsed().as_millis() as u64,
                );
            }
        }

        DiagnosticResult::failure(
            "Internet Connectivity",
            "Unable to reach any test servers",
            start.elapsed().as_millis() as u64,
            vec![
                "Check your internet connection",
                "Verify network cables are connected",
                "Restart your router/modem",
            ],
        )
    }

    /// Tests DNS resolution
    pub fn test_dns_resolution() -> DiagnosticResult {
        let start = Instant::now();
        let test_domains = ["google.com", "cloudflare.com", "github.com"];

        for domain in test_domains {
            let addr_str = format!("{}:80", domain);
            if let Ok(mut addrs) = addr_str.to_socket_addrs() {
                if addrs.next().is_some() {
                    return DiagnosticResult::success(
                        "DNS Resolution",
                        &format!("Successfully resolved {}", domain),
                        start.elapsed().as_millis() as u64,
                    );
                }
            }
        }

        DiagnosticResult::failure(
            "DNS Resolution",
            "Unable to resolve domain names",
            start.elapsed().as_millis() as u64,
            vec![
                "Check DNS server settings",
                "Try using 8.8.8.8 or 1.1.1.1 as DNS servers",
                "Verify network configuration",
            ],
        )
    }

    /// Tests connection to the rendezvous server
    pub fn test_rendezvous_server() -> DiagnosticResult {
        let start = Instant::now();
        let server = Config::get_rendezvous_server();
        
        if server.is_empty() {
            return DiagnosticResult::failure(
                "Rendezvous Server",
                "No rendezvous server configured",
                start.elapsed().as_millis() as u64,
                vec![
                    "Configure a rendezvous server in settings",
                    "Contact your IT administrator",
                ],
            );
        }

        // Try to resolve and connect
        match server.to_socket_addrs() {
            Ok(mut addrs) => {
                if let Some(addr) = addrs.next() {
                    match TcpStream::connect_timeout(&addr, DEFAULT_TIMEOUT) {
                        Ok(_) => {
                            return DiagnosticResult::success(
                                "Rendezvous Server",
                                &format!("Successfully connected to {}", server),
                                start.elapsed().as_millis() as u64,
                            );
                        }
                        Err(e) => {
                            return DiagnosticResult::failure(
                                "Rendezvous Server",
                                &format!("Connection failed: {}", e),
                                start.elapsed().as_millis() as u64,
                                vec![
                                    "Server may be temporarily unavailable",
                                    "Check firewall settings",
                                    "Verify server address is correct",
                                ],
                            );
                        }
                    }
                }
            }
            Err(e) => {
                return DiagnosticResult::failure(
                    "Rendezvous Server",
                    &format!("Cannot resolve server address: {}", e),
                    start.elapsed().as_millis() as u64,
                    vec![
                        "Check server address format",
                        "Verify DNS resolution is working",
                    ],
                );
            }
        }

        DiagnosticResult::failure(
            "Rendezvous Server",
            "Unable to connect to rendezvous server",
            start.elapsed().as_millis() as u64,
            vec!["Check network connectivity and server status"],
        )
    }

    /// Tests connection to a relay server
    pub fn test_relay_server() -> DiagnosticResult {
        let start = Instant::now();
        
        // Get configured relay server or use default
        let relay = Config::get_option("relay-server");
        
        if relay.is_empty() {
            return DiagnosticResult::success(
                "Relay Server",
                "No custom relay server configured (using default)",
                start.elapsed().as_millis() as u64,
            );
        }

        match relay.to_socket_addrs() {
            Ok(mut addrs) => {
                if let Some(addr) = addrs.next() {
                    match TcpStream::connect_timeout(&addr, DEFAULT_TIMEOUT) {
                        Ok(_) => {
                            return DiagnosticResult::success(
                                "Relay Server",
                                &format!("Successfully connected to {}", relay),
                                start.elapsed().as_millis() as u64,
                            );
                        }
                        Err(e) => {
                            return DiagnosticResult::failure(
                                "Relay Server",
                                &format!("Connection failed: {}", e),
                                start.elapsed().as_millis() as u64,
                                vec![
                                    "Check relay server is running",
                                    "Verify firewall allows connection",
                                ],
                            );
                        }
                    }
                }
            }
            Err(_) => {}
        }

        DiagnosticResult::failure(
            "Relay Server",
            "Unable to resolve relay server",
            start.elapsed().as_millis() as u64,
            vec!["Verify relay server address is correct"],
        )
    }

    /// Tests if local ports are available
    pub fn test_local_ports() -> DiagnosticResult {
        let start = Instant::now();
        let test_ports = [21115, 21116, 21117, 21118, 21119];
        let mut available = Vec::new();
        let mut in_use = Vec::new();

        for port in test_ports {
            let addr: SocketAddr = format!("127.0.0.1:{}", port).parse().unwrap();
            match TcpStream::connect_timeout(&addr, Duration::from_millis(100)) {
                Ok(_) => in_use.push(port),
                Err(_) => available.push(port),
            }
        }

        if in_use.is_empty() {
            DiagnosticResult::success(
                "Local Ports",
                &format!("Ports {:?} are available", test_ports),
                start.elapsed().as_millis() as u64,
            )
        } else {
            DiagnosticResult::failure(
                "Local Ports",
                &format!("Ports {:?} are in use", in_use),
                start.elapsed().as_millis() as u64,
                vec![
                    "Close applications using these ports",
                    "Check for multiple RustDesk instances",
                ],
            )
        }
    }

    /// Tests UDP connectivity
    pub fn test_udp_connectivity() -> DiagnosticResult {
        let start = Instant::now();

        match UdpSocket::bind("0.0.0.0:0") {
            Ok(socket) => {
                // Try to send to a public server
                let test_addr: SocketAddr = "8.8.8.8:53".parse().unwrap();
                if let Err(e) = socket.send_to(&[0u8; 1], test_addr) {
                    return DiagnosticResult::failure(
                        "UDP Connectivity",
                        &format!("UDP send failed: {}", e),
                        start.elapsed().as_millis() as u64,
                        vec![
                            "Check UDP is not blocked by firewall",
                            "Some networks block UDP traffic",
                        ],
                    );
                }

                DiagnosticResult::success(
                    "UDP Connectivity",
                    "UDP socket created and can send packets",
                    start.elapsed().as_millis() as u64,
                )
            }
            Err(e) => {
                DiagnosticResult::failure(
                    "UDP Connectivity",
                    &format!("Cannot create UDP socket: {}", e),
                    start.elapsed().as_millis() as u64,
                    vec![
                        "Check for port conflicts",
                        "Verify network permissions",
                    ],
                )
            }
        }
    }

    /// Gets current network information
    pub fn get_network_info() -> HashMap<String, String> {
        let mut info = HashMap::new();

        // Local IP detection
        if let Ok(socket) = UdpSocket::bind("0.0.0.0:0") {
            if socket.connect("8.8.8.8:53").is_ok() {
                if let Ok(local_addr) = socket.local_addr() {
                    info.insert("local_ip".to_string(), local_addr.ip().to_string());
                }
            }
        }

        // Configured servers
        let rendezvous = Config::get_rendezvous_server();
        if !rendezvous.is_empty() {
            info.insert("rendezvous_server".to_string(), rendezvous);
        }

        let relay = Config::get_option("relay-server");
        if !relay.is_empty() {
            info.insert("relay_server".to_string(), relay);
        }

        // NAT type
        let nat_type = Config::get_nat_type();
        info.insert("nat_type".to_string(), nat_type.to_string());

        // Proxy settings
        if let Some(proxy) = Config::get_socks() {
            info.insert("proxy_configured".to_string(), "true".to_string());
            info.insert("proxy_address".to_string(), format!("{}:{}", proxy.proxy, proxy.port));
        } else {
            info.insert("proxy_configured".to_string(), "false".to_string());
        }

        info
    }

    /// Quick connectivity check
    pub fn quick_check() -> (bool, String) {
        let result = Self::test_rendezvous_server();
        (result.passed, result.details)
    }

    /// Measures latency to a host
    pub fn measure_latency(host: &str, port: u16) -> Option<u64> {
        let addr_str = format!("{}:{}", host, port);
        if let Ok(addr) = addr_str.parse::<SocketAddr>() {
            let start = Instant::now();
            if TcpStream::connect_timeout(&addr, DEFAULT_TIMEOUT).is_ok() {
                return Some(start.elapsed().as_millis() as u64);
            }
        }
        None
    }
}

// Convenience function to run diagnostics and get report
pub fn run_diagnostics() -> DiagnosticReport {
    NetworkDiagnostics::run_all_tests()
}

// Quick check function
pub fn quick_connectivity_check() -> (bool, String) {
    NetworkDiagnostics::quick_check()
}

// Get network info as JSON-like string
pub fn get_network_info_json() -> String {
    let info = NetworkDiagnostics::get_network_info();
    serde_json::to_string_pretty(&info).unwrap_or_else(|_| "{}".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_diagnostic_result_success() {
        let result = DiagnosticResult::success("Test", "Details", 100);
        assert!(result.passed);
        assert!(result.suggestions.is_empty());
    }

    #[test]
    fn test_diagnostic_result_failure() {
        let result = DiagnosticResult::failure("Test", "Failed", 100, vec!["Try this"]);
        assert!(!result.passed);
        assert_eq!(result.suggestions.len(), 1);
    }

    #[test]
    fn test_diagnostic_report() {
        let results = vec![
            DiagnosticResult::success("Test1", "OK", 10),
            DiagnosticResult::failure("Test2", "Failed", 20, vec!["Fix it"]),
        ];
        let report = DiagnosticReport {
            results,
            total_duration_ms: 30,
            timestamp: 0,
        };

        assert_eq!(report.passed_count(), 1);
        assert_eq!(report.failed_count(), 1);
        assert!(!report.all_passed());
    }

    #[test]
    fn test_network_info() {
        let info = NetworkDiagnostics::get_network_info();
        // Should at least have some entries
        assert!(info.contains_key("proxy_configured"));
    }
}
