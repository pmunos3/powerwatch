//! Diagnostic probe: brute-force GET_REPORT parameter matrix for report 0x32.
//! Run: cargo run -p vertiv-psa --example probe
use std::time::Duration;

fn main() -> rusb::Result<()> {
    let handle = rusb::open_device_with_vid_pid(0x10af, 0x0002).ok_or(rusb::Error::NoDevice)?;
    println!(
        "active config: {:?}",
        handle
            .device()
            .active_config_descriptor()
            .map(|c| c.number())
    );

    if handle.kernel_driver_active(0).unwrap_or(false) {
        handle.detach_kernel_driver(0)?;
        println!("detached kernel driver iface 0");
    }
    handle.claim_interface(0)?;
    println!("claimed iface 0");

    // Matrix: report type (1=Input, 2=Output, 3=Feature) x wIndex (0,1) x len (4,8)
    for rtype in [1u16, 2, 3] {
        for windex in [0u16, 1] {
            for len in [4usize, 8] {
                let value = (rtype << 8) | 0x32;
                let mut b = [0u8; 8];
                let r = handle.read_control(
                    0xa1,
                    0x01,
                    value,
                    windex,
                    &mut b[..len],
                    Duration::from_millis(300),
                );
                match r {
                    Ok(n) => println!(
                        "rtype={rtype} wIndex={windex} len={len} => Ok({n}) data={:02x?}",
                        &b[..n.min(len)]
                    ),
                    Err(e) => println!("rtype={rtype} wIndex={windex} len={len} => Err({e})"),
                }
            }
        }
    }

    // Compare report-type bytes on frequency/voltage reports
    for id in [0x18u16, 0x19, 0x1c] {
        for rtype in [1u16, 2, 3] {
            let mut b = [0u8; 8];
            let r = handle.read_control(
                0xa1,
                0x01,
                (rtype << 8) | id,
                1,
                &mut b,
                Duration::from_millis(300),
            );
            match r {
                Ok(n) => println!("cmp id={id:#04x} rtype={rtype} => Ok({n}) {:02x?}", &b[..n]),
                Err(e) => println!("cmp id={id:#04x} rtype={rtype} => Err({e})"),
            }
        }
    }
    Ok(())
}
