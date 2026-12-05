//! Minimal CLI entry point for Vayulyn (Phase 0).

use vayulyn_core::{sanitize_filename, ProbeMetadata, SegmentPlanner, DEFAULT_MIN_SPLIT_BYTES};

fn main() {
    println!(
        "Vayulyn v{} — Swift as wind, seamless as water.",
        env!("CARGO_PKG_VERSION")
    );
    println!("Engine status: Phase 0 core initialized (#![forbid(unsafe_code)])\n");

    // 1. Demonstrate Dynamic In-Half File Segmentation
    let simulated_file_size = 100 * 1024 * 1024; // 100 MiB
    if let Some(mut planner) = SegmentPlanner::new(simulated_file_size, DEFAULT_MIN_SPLIT_BYTES) {
        println!(
            "[Dynamic Bisection Demo] Target size: {} MiB",
            planner.total_size() / (1024 * 1024)
        );
        planner.record_progress(0, 10 * 1024 * 1024); // Segment 0 downloaded 10 MiB

        for worker_join in 1..=3 {
            if let Some(new_seg) = planner.split_largest() {
                let mib_whole = new_seg.total_bytes() / (1024 * 1024);
                let mib_tenth = ((new_seg.total_bytes() % (1024 * 1024)) * 10) / (1024 * 1024);
                println!(
                    "  Worker #{worker_join} joined -> stole segment #{} ({}..={} | {mib_whole}.{mib_tenth} MiB)",
                    new_seg.id, new_seg.start, new_seg.end
                );
            }
        }

        println!(
            "  Active segment map ({} segments):",
            planner.segments().len()
        );
        for seg in planner.segments() {
            println!(
                "    - Segment #{}: [{}..={}] downloaded={} B, remaining={} B",
                seg.id,
                seg.start,
                seg.end,
                seg.downloaded,
                seg.remaining_bytes()
            );
        }
    }

    // 2. Demonstrate Security-First Filename Sanitizer
    let untrusted = "../../etc/CON:evil*.exe?token=xyz";
    let safe_name = sanitize_filename(untrusted);
    let url_name = ProbeMetadata::filename_from_url(
        "https://cdn.example.com/files/ubuntu-24.04.iso?signature=deadbeef",
    );
    println!("\n[Security Sanitizer Demo]");
    println!("  Untrusted header : {untrusted}");
    println!("  Sanitized output : {safe_name}");
    println!("  From signed URL  : {url_name}");
}
