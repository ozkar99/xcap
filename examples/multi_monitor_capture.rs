use fs_extra::dir;
use std::time::Instant;
use xcap::{Monitor, XCapResult};

fn normalized(filename: String) -> String {
    filename.replace(['|', '\\', ':', '/', '"'], "")
}

fn main() -> XCapResult<()> {
    let start = Instant::now();
    let virtual_bounds = Monitor::virtual_display()?;
    let monitors = Monitor::all()?;

    println!("Virtual display: {virtual_bounds:?}");
    println!("Detected {} monitor(s):", monitors.len());

    dir::create_all("target/multi_monitor", true).unwrap();

    for (idx, monitor) in monitors.iter().enumerate() {
        let bounds = monitor.bounds()?;
        let role = if monitor.is_primary().unwrap_or(false) {
            "PRIMARY"
        } else {
            "secondary"
        };
        let friendly = monitor.friendly_name()?;
        let (cx, cy) = monitor.to_global((bounds.width / 2) as i32, (bounds.height / 2) as i32)?;
        let from_pt = Monitor::from_point(cx, cy)?.id()?;

        println!(
            "  [{idx}] {} ({friendly}, {role}) id={} bounds={bounds:?} scale={:.2}x from_point({cx}, {cy})->id={from_pt}",
            monitor.name()?,
            monitor.id()?,
            monitor.scale_factor()?
        );

        let t0 = Instant::now();
        let image = monitor.capture_image()?;
        let path = format!(
            "target/multi_monitor/monitor-{idx}-{}.png",
            normalized(friendly)
        );
        image.save(&path).unwrap();
        println!(
            "      saved {}x{} -> {path} ({:?})",
            image.width(),
            image.height(),
            t0.elapsed()
        );
    }

    let t0 = Instant::now();
    let full = Monitor::capture_all()?;
    let full_path = "target/multi_monitor/virtual_desktop.png";
    full.save(full_path).unwrap();
    println!(
        "Full virtual desktop: {}x{} -> {full_path} ({:?})",
        full.width(),
        full.height(),
        t0.elapsed()
    );

    if monitors.len() >= 2 {
        let m0 = monitors[0].bounds()?;
        let m1 = monitors[1].bounds()?;
        // Capture a 400x300 window straddling the boundary between the first two monitors when adjacent.
        let seam_x = if m1.x >= m0.right() {
            m0.right() - 200
        } else {
            m0.x
        };
        let seam_y = m0.y.max(m1.y);
        let t0 = Instant::now();
        let seam = Monitor::capture_virtual_region(seam_x, seam_y, 400, 300)?;
        let seam_path = "target/multi_monitor/seam_region.png";
        seam.save(seam_path).unwrap();
        println!(
            "Cross-monitor seam ({seam_x}, {seam_y}, 400x300): {}x{} -> {seam_path} ({:?})",
            seam.width(),
            seam.height(),
            t0.elapsed()
        );
    }

    println!("Total elapsed: {:?}", start.elapsed());
    Ok(())
}
