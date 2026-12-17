// SPDX-License-Identifier: MPL-2.0
//! Timing probe for a directory of samples. Set ROSOOM_SAMPLES to run it:
//! each line gives the best of three runs, to discount a busy machine.
use rosoom_core::*;
use rosoom_render::*;
use std::{cell::Cell, time::Instant};
#[test]
fn samples() {
    let Ok(dir) = std::env::var("ROSOOM_SAMPLES") else {
        return;
    };
    let mut names = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect::<Vec<_>>();
    names.sort();
    for path in names {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let data = std::fs::read(&path).unwrap();
        let mut parse_ms = u128::MAX;
        let mut parsed = None;
        for _ in 0..3 {
            let start = Instant::now();
            parsed = Some(parse(&data));
            parse_ms = parse_ms.min(start.elapsed().as_millis());
        }
        let d = match parsed.unwrap() {
            Ok(d) => d,
            Err(e) => {
                println!("sample {name} parse={parse_ms} error={e}");
                continue;
            }
        };
        let p = &d.pages[0];
        for zoom in [1., 10.] {
            let scale = 2800. / p.width.max(p.height);
            let (mut elapsed, mut gap, mut polls, mut result) = (u128::MAX, u128::MAX, 0, None);
            for _ in 0..3 {
                let now = Instant::now();
                let last = Cell::new(now);
                let worst = Cell::new(0);
                let count = Cell::new(0);
                let r = viewport_report(
                    p,
                    (scale * p.width).round().max(1.) as u32,
                    (scale * p.height).round().max(1.) as u32,
                    Transform::from_scale(scale * zoom, scale * zoom),
                    &LocalText,
                    &|| {
                        count.set(count.get() + 1);
                        worst.set(
                            worst
                                .get()
                                .max(last.replace(Instant::now()).elapsed().as_millis()),
                        );
                        false
                    },
                );
                elapsed = elapsed.min(now.elapsed().as_millis());
                gap = gap.min(worst.get());
                polls = count.get();
                result = Some(r.map(|r| r.partial).map_err(|e| e.to_string()));
            }
            println!(
                "sample {name} {zoom}x parse={parse_ms} elapsed={elapsed} gap={gap} polls={polls} external={} result={:?}",
                d.external.len(),
                result.unwrap()
            );
        }
    }
}
