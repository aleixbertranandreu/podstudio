//! Phase 3 R&D Proof-of-Concept for Windows:
//!
//! 1. Builds a Bluetooth SIG PnP Information / Device ID (DID `0x1200`) SDP record
//!    advertising `VendorID = 0x004C` (Apple Inc.) and registers it with the local
//!    Windows Bluetooth stack via `WSASetServiceW(RNRSERVICE_REGISTER)`.
//! 2. Optional `--probe-att <AA:BB:CC:DD:EE:FF>`: opens an L2CAP channel on `PSM 0x001F`
//!    through `PodStudioAAP.sys` (`KmdfL2capChannel::connect_psm`) and sends an ATT
//!    Read Request for handle `0x0018` (Custom Transparency) to verify whether the
//!    headphones accepted the Apple DeviceID (returns 25/26 floats vs error `0x0E`).

/// Builds a valid raw Bluetooth SDP record for PnP Information (`UUID 0x1200`)
/// with `VendorID = 0x004C` (Apple Inc.), `VendorIDSource = 0x0001` (Bluetooth SIG).
pub fn build_apple_did_sdp_record() -> Vec<u8> {
    // Raw SDP Sequence (0x35 <len>) of Attribute ID (0x09 u16) + Value pairs:
    let mut attrs: Vec<u8> = Vec::new();

    // 0x0001: ServiceClassIDList -> Sequence { UUID16(0x1200 = PnPInformation) }
    attrs.extend_from_slice(&[0x09, 0x00, 0x01, 0x35, 0x03, 0x19, 0x12, 0x00]);
    // 0x0200: SpecificationID -> uint16(0x0103 = DID v1.3)
    attrs.extend_from_slice(&[0x09, 0x02, 0x00, 0x09, 0x01, 0x03]);
    // 0x0201: VendorID -> uint16(0x004C = Apple Inc.)
    attrs.extend_from_slice(&[0x09, 0x02, 0x01, 0x09, 0x00, 0x4C]);
    // 0x0202: ProductID -> uint16(0x0000)
    attrs.extend_from_slice(&[0x09, 0x02, 0x02, 0x09, 0x00, 0x00]);
    // 0x0203: Version -> uint16(0x0000)
    attrs.extend_from_slice(&[0x09, 0x02, 0x03, 0x09, 0x00, 0x00]);
    // 0x0204: PrimaryRecord -> bool(true)
    attrs.extend_from_slice(&[0x09, 0x02, 0x04, 0x28, 0x01]);
    // 0x0205: VendorIDSource -> uint16(0x0001 = Bluetooth SIG)
    attrs.extend_from_slice(&[0x09, 0x02, 0x05, 0x09, 0x00, 0x01]);

    let mut rec = Vec::with_capacity(2 + attrs.len());
    rec.push(0x35); // Data Element Sequence, 1-byte length
    rec.push(attrs.len() as u8);
    rec.extend_from_slice(&attrs);
    rec
}

#[cfg(windows)]
fn run_windows() -> i32 {
    use podstudio_windows::kmdf_bridge::KmdfL2capChannel;
    use std::io::{self, Write};
    use windows::core::PWSTR;
    use windows::Win32::Devices::Bluetooth::BTH_SET_SERVICE;
    use windows::Win32::Networking::WinSock::{
        WSACleanup, WSAGetLastError, WSASetServiceW, WSAStartup, RNRSERVICE_DELETE,
        RNRSERVICE_REGISTER, WSADATA, WSAQUERYSETW,
    };
    use windows::Win32::System::Com::BLOB;

    const NS_BTH: u32 = 16;
    const BTH_SDP_VERSION: u32 = 1;

    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(pos) = args.iter().position(|a| a == "--probe-att") {
        let Some(mac) = args.get(pos + 1) else {
            eprintln!("Usage: podstudio-sdp-poc.exe --probe-att AA:BB:CC:DD:EE:FF");
            return 2;
        };
        println!("[ATT PoC] Opening PodStudioAAP.sys channel for {mac} on PSM 0x001F...");
        let ch = match KmdfL2capChannel::open_for_mac(mac) {
            Ok(c) => c,
            Err(e) => {
                eprintln!("[ATT PoC] Failed to open KMDF driver: {e}");
                return 1;
            }
        };
        if let Err(e) = ch.connect_psm(mac, 0x001F, 512) {
            eprintln!("[ATT PoC] L2CAP PSM 0x001F connect failed: {e}");
            eprintln!("          If PodStudio is open, quit it from its icon first: the driver holds");
            eprintln!("          one connection at a time.");
            return 1;
        }
        // ATT Read Request (0x0A) for handle 0x0018 (Custom Transparency)
        let req = [0x0Au8, 0x18, 0x00];
        if let Err(e) = ch.send_aap(&req) {
            eprintln!("[ATT PoC] ATT send failed: {e}");
            return 1;
        }
        let mut buf = [0u8; 512];
        match ch.recv_aap(&mut buf, 4_000) {
            Ok(n) => {
                let hex: Vec<String> = buf[..n].iter().map(|b| format!("{b:02X}")).collect();
                println!("[ATT PoC] Received {n} bytes: {}", hex.join(" "));
                if n >= 5 && buf[0] == 0x01 && buf[4] == 0x0E {
                    println!("[ATT PoC] Result: REFUSED (0x0E) — headphones do NOT see Apple DID 0x004C on this PC.");
                } else if n > 1 && buf[0] == 0x0B {
                    println!("[ATT PoC] Result: SUCCESS! Headphones accepted ATT Read for Custom Transparency!");
                }
                return 0;
            }
            Err(e) => {
                eprintln!("[ATT PoC] ATT recv failed: {e}");
                return 1;
            }
        }
    }

    let raw_sdp = build_apple_did_sdp_record();
    println!(
        "[SDP PoC] Built Apple DID (0x1200, VID=0x004C) SDP record ({} bytes).",
        raw_sdp.len()
    );

    unsafe {
        let mut wsa = WSADATA::default();
        let rc = WSAStartup(0x0202, &mut wsa);
        if rc != 0 {
            eprintln!("[SDP PoC] WSAStartup failed: {rc}");
            return 1;
        }

        let mut sdp_version: u32 = BTH_SDP_VERSION;
        let mut record_handle: u64 = 0;

        // Allocate BTH_SET_SERVICE header + trailing raw SDP bytes
        let hdr_size = std::mem::size_of::<BTH_SET_SERVICE>();
        let total = hdr_size + raw_sdp.len();
        // Aligned for the structure at its start, which a Vec<u8> isn't.
        let mut set_buf = vec![0u64; total.div_ceil(8)];
        let bth_set = set_buf.as_mut_ptr().cast::<BTH_SET_SERVICE>();
        (*bth_set).pSdpVersion = &mut sdp_version;
        (*bth_set).pRecordHandle = (&mut record_handle as *mut u64).cast();
        (*bth_set).fCodService = 0;
        (*bth_set).ulRecordLength = raw_sdp.len() as u32;
        std::ptr::copy_nonoverlapping(raw_sdp.as_ptr(), (*bth_set).pRecord.as_mut_ptr(), raw_sdp.len());

        let mut blob = BLOB {
            cbSize: total as u32,
            pBlobData: set_buf.as_mut_ptr().cast(),
        };
        let mut name_w: Vec<u16> = "PodStudio Apple DID PoC\0".encode_utf16().collect();
        let qs = WSAQUERYSETW {
            dwSize: std::mem::size_of::<WSAQUERYSETW>() as u32,
            lpszServiceInstanceName: PWSTR(name_w.as_mut_ptr()),
            dwNameSpace: NS_BTH,
            lpBlob: &mut blob,
            ..Default::default()
        };

        let reg_rc = WSASetServiceW(&qs, RNRSERVICE_REGISTER, 0);
        if reg_rc != 0 {
            let err = WSAGetLastError();
            eprintln!(
                "[SDP PoC] WSASetServiceW(REGISTER) FAILED with WSA error {} (0x{:08X}).",
                err.0, err.0
            );
            eprintln!("          (Windows bthport.sys rejected user-mode DID 0x1200 registration.)");
            let _ = WSACleanup();
            return 1;
        }

        println!(
            "[SDP PoC] SUCCESS! Registered SDP DID 0x004C record (handle = 0x{record_handle:X})."
        );
        println!("          Now re-pair your AirPods in Windows Settings, then run:");
        println!("          podstudio-sdp-poc.exe --probe-att <YOUR_AIRPODS_MAC>");
        print!("Press ENTER to unregister the SDP record and exit... ");
        let _ = io::stdout().flush();
        let mut line = String::new();
        let _ = io::stdin().read_line(&mut line);

        let _ = WSASetServiceW(&qs, RNRSERVICE_DELETE, 0);
        let _ = WSACleanup();
        println!("[SDP PoC] Unregistered cleanly.");
    }
    0
}

#[cfg(not(windows))]
fn run_windows() -> i32 {
    let rec = build_apple_did_sdp_record();
    println!(
        "podstudio-sdp-poc runs on Windows 10/11 (Apple DID 0x004C SDP record: {} bytes).",
        rec.len()
    );
    0
}

fn main() {
    std::process::exit(run_windows());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apple_did_sdp_record_contains_vid_004c() {
        let rec = build_apple_did_sdp_record();
        assert_eq!(rec[0], 0x35);
        assert_eq!(rec[1] as usize, rec.len() - 2);
        // Contains VendorID attribute 0x0201 -> uint16 0x004C
        assert!(rec.windows(6).any(|w| w == [0x09, 0x02, 0x01, 0x09, 0x00, 0x4C]));
        // Contains PnP Information UUID 0x1200
        assert!(rec.windows(3).any(|w| w == [0x19, 0x12, 0x00]));
    }
}
