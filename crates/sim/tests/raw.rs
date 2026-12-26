// SPDX-License-Identifier: GPL-3.0-or-later
use lunarschem_sim::raw::*;
#[allow(unused_imports)]
use lunarschem_sim::*;

#[test]
fn a_damaged_file_reaches_the_engine_as_a_sim_error() {
    assert!(matches!(parse_raw_bytes(b""), Err(SimError::RawParse(_))));
    assert!(matches!(
        parse_raw_bytes(b"Title: t\nPlotname: p\nFlags: real\nNo. Variables: 1\nNo. Points: 1\nVariables:\n\t0\ttime\ttime\nValues:\n"),
        Err(SimError::RawParse(_))
    ));
    let opts = RawLoadOptions {
        max_bytes: 4,
        ..RawLoadOptions::in_memory()
    };
    assert!(matches!(
        parse_raw_bytes_with_options(b"Title: too long", &opts),
        Err(SimError::RawParse(_) | SimError::LimitExceeded(_))
    ));
}

#[test]
fn a_growing_file_previews_its_complete_rows() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::temp_dir().join(format!("lunarschem-live-{}.raw", std::process::id()));
    let mut bytes = b"Title: t\nPlotname: Transient Analysis\nFlags: real\nNo. Variables: 2\n\
No. Points: 0       \nVariables:\n\t0\ttime\ttime\n\t1\tv(a)\tvoltage\nBinary:\n"
        .to_vec();
    for i in 0..100u32 {
        bytes.extend(f64::from(i).to_le_bytes());
        bytes.extend(f64::from(i * 2).to_le_bytes());
    }
    // Half of the next row is on disk.
    bytes.extend([0u8; 8]);
    std::fs::write(&path, &bytes)?;

    let all = lunarschem_sim::preview_raw(&path, 1 << 20).ok_or("no preview")?;
    assert_eq!((all.points, all.every), (100, 1));
    let thin = lunarschem_sim::preview_raw(&path, 160).ok_or("no preview")?;
    assert_eq!((thin.points, thin.every), (100, 10));
    let data = lunarschem_sim::parse_raw_bytes(&thin.raw)?;
    let times = data
        .plots
        .first()
        .and_then(|p| p.x_values())
        .ok_or("no time")?;
    // Every tenth point, and the newest.
    assert_eq!(times.len(), 11);
    assert_eq!(times.last(), Some(&99.0));
    std::fs::remove_file(path)?;
    Ok(())
}
