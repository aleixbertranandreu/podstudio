//! Zero-dependency OpenTrack UDP transmitter (6-DOF little-endian `f64[6]`).
//!
//! Streams live AirPods Pro/Max IMU `[x=0, y=0, z=0, yaw, pitch, roll]` directly to
//! OpenTrack (default `127.0.0.1:4242`) for flight simulators, racing sims, and spatial VR.

use crate::state::HeadTrackingImu;
use std::io;
use std::net::{SocketAddr, UdpSocket};

pub struct OpenTrackBridge {
    socket: UdpSocket,
    target: SocketAddr,
    pub enabled: bool,
}

impl OpenTrackBridge {
    pub fn new(target: &str) -> io::Result<Self> {
        let addr: SocketAddr = target
            .parse()
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
        let socket = UdpSocket::bind("0.0.0.0:0")?;
        socket.set_nonblocking(true)?;
        Ok(Self {
            socket,
            target: addr,
            enabled: false,
        })
    }

    pub fn set_target(&mut self, target: &str) -> io::Result<()> {
        self.target = target
            .parse()
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
        Ok(())
    }

    pub fn send_imu(&self, imu: &HeadTrackingImu) -> io::Result<usize> {
        if !self.enabled {
            return Ok(0);
        }
        let payload = encode_opentrack_packet(imu);
        self.socket.send_to(&payload, self.target)
    }
}

/// Encode OpenTrack's 48-byte little-endian `double[6]` frame: `[X, Y, Z, Yaw, Pitch, Roll]`.
pub fn encode_opentrack_packet(imu: &HeadTrackingImu) -> [u8; 48] {
    let values: [f64; 6] = [
        0.0,
        0.0,
        0.0,
        imu.yaw_deg as f64,
        imu.pitch_deg as f64,
        imu.roll_deg as f64,
    ];
    let mut out = [0u8; 48];
    for (i, v) in values.iter().enumerate() {
        out[i * 8..(i + 1) * 8].copy_from_slice(&v.to_le_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_opentrack_packet_layout() {
        let imu = HeadTrackingImu {
            yaw_deg: 22.5,
            pitch_deg: -10.0,
            roll_deg: 5.25,
            ..Default::default()
        };
        let bytes = encode_opentrack_packet(&imu);
        let yaw = f64::from_le_bytes(bytes[24..32].try_into().unwrap());
        let pitch = f64::from_le_bytes(bytes[32..40].try_into().unwrap());
        let roll = f64::from_le_bytes(bytes[40..48].try_into().unwrap());
        assert!((yaw - 22.5).abs() < 1e-6);
        assert!((pitch + 10.0).abs() < 1e-6);
        assert!((roll - 5.25).abs() < 1e-6);
    }
}
