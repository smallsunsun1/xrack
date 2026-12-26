//! PNG comparisons in RGBA8 units. The per-channel bound catches local
//! errors, while the sum catches small biases spread across the frame.
use frame_cases::Result;
use std::{fs, io::Cursor, path::PathBuf};

#[derive(Debug, Clone, Copy)]
pub(super) enum Policy {
    Exact,
    Font,
    Canvas,
    Spatial,
}
impl Policy {
    fn limits(self, pixels: usize) -> (u8, usize) {
        match self {
            Self::Exact => (0, 0),
            Self::Font => (1, pixels / 8),
            Self::Canvas => (2, pixels),
            Self::Spatial => (3, pixels / 2),
        }
    }
}

pub(super) fn decode(data: &[u8], [width, height]: [u32; 2]) -> Result<Vec<u8>> {
    let mut reader = png::Decoder::new(Cursor::new(data)).read_info()?;
    let mut rgba = vec![0; (width * height * 4) as usize];
    let info = reader.next_frame(&mut rgba)?;
    assert_eq!(
        (info.width, info.height, info.color_type, info.bit_depth),
        (width, height, png::ColorType::Rgba, png::BitDepth::Eight)
    );
    Ok(rgba)
}

#[derive(Debug)]
struct Mismatch {
    changed: usize,
    worst: usize,
    peak: u8,
    total: usize,
    alpha: bool,
}

fn mismatch(a: &[u8], b: &[u8], policy: Policy) -> Option<Mismatch> {
    assert_eq!(a.len(), b.len());
    assert_eq!(a.len() % 4, 0);
    if a == b {
        return None;
    }
    let mut m = Mismatch {
        changed: 0,
        worst: 0,
        peak: 0,
        total: 0,
        alpha: false,
    };
    for (i, (pixel, reference)) in a.chunks_exact(4).zip(b.chunks_exact(4)).enumerate() {
        if pixel == reference {
            continue;
        }
        m.changed += 1;
        for c in 0..3 {
            let d = pixel[c].abs_diff(reference[c]);
            m.total += usize::from(d);
            if d > m.peak {
                if !m.alpha {
                    m.worst = i;
                }
                m.peak = d;
            }
        }
        if pixel[3] != reference[3] && !m.alpha {
            m.alpha = true;
            m.worst = i;
        }
    }
    let (peak, total) = policy.limits(a.len() / 4);
    (m.alpha || m.peak > peak || m.total > total).then_some(m)
}

#[cfg(test)]
pub(super) fn different(a: &[u8], b: &[u8], policy: Policy) -> bool {
    mismatch(a, b, policy).is_some()
}

pub(super) fn compare(
    size: [u32; 2],
    kind: &str,
    context: &str,
    actual: &[u8],
    reference: &[u8],
    policy: Policy,
) -> Result {
    let [width, height] = size;
    assert_eq!(actual.len(), (width * height * 4) as usize, "{context}");
    if let Some(m) = mismatch(actual, reference, policy) {
        if let Some(dir) = std::env::var_os("TEST_UNDECLARED_OUTPUTS_DIR") {
            let folder = PathBuf::from(dir).join(kind);
            fs::create_dir_all(&folder)?;
            let diff: Vec<u8> = actual
                .chunks_exact(4)
                .zip(reference.chunks_exact(4))
                .flat_map(|(a, b)| {
                    if a == b {
                        [0, 0, 0, 255]
                    } else {
                        [255, 0, 80, 255]
                    }
                })
                .collect();
            for (name, pixels) in [
                ("actual", actual),
                ("expected", reference),
                ("difference", diff.as_slice()),
            ] {
                let mut writer = png::Encoder::new(
                    fs::File::create(folder.join(format!("{name}.png")))?,
                    width,
                    height,
                );
                writer.set_color(png::ColorType::Rgba);
                writer.set_depth(png::BitDepth::Eight);
                writer.write_header()?.write_image_data(pixels)?;
            }
        }
        let i = m.worst;
        let at = 4 * i;
        return Err(format!(
            "{context}: {} differing pixels, peak RGB {}, total {}, alpha mismatch {}, policy {policy:?}, worst ({}, {}) actual {:?}, expected {:?}",
            m.changed,m.peak,m.total,m.alpha,
            i%width as usize,i/width as usize,&actual[at..at+4],&reference[at..at+4]).into());
    }
    Ok(())
}

#[test]
fn thresholds_reject_missing_ink_color_drift_and_alpha_errors() {
    let before = [128; 4 * 128];
    for policy in [Policy::Exact, Policy::Font, Policy::Canvas, Policy::Spatial] {
        let (cap, _) = policy.limits(128);
        let mut after = before;
        after[0] += cap;
        assert!(mismatch(&after, &before, policy).is_none());
        after[0] += 1;
        assert!(mismatch(&after, &before, policy).is_some());
        after = before;
        after[3] -= 1;
        assert!(mismatch(&after, &before, policy).unwrap().alpha);
        after = before;
        for p in after.chunks_exact_mut(4) {
            p[0] += 1;
            p[1] += 1;
            p[2] += 1;
        }
        assert!(mismatch(&after, &before, policy).is_some());
    }
}
