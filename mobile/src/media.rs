//! Cover pictures.
#[derive(Clone)]
pub struct Cover {
    pub w: u32,
    pub h: u32,
    pub bgra: Vec<u8>,
}

/// Larger pictures are scaled down to this.
const MAX: u32 = 1200;

/// The player's buttons, as music.rs takes them.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Command {
    Toggle,
    Next,
    Previous,
    /// To this many seconds.
    Seek(f32),
}

pub fn decode(bytes: &[u8]) -> Result<Cover, image::ImageError> {
    decode_to(bytes, MAX)
}

pub fn decode_to(bytes: &[u8], most: u32) -> Result<Cover, image::ImageError> {
    let mut img = image::load_from_memory(bytes)?;
    if img.width().max(img.height()) > most {
        img = img.thumbnail(most, most);
    }
    let mut px = img.to_rgba8();
    let (w, h) = px.dimensions();
    px.chunks_exact_mut(4).for_each(|c| c.swap(0, 2));
    Ok(Cover { w, h, bgra: px.into_raw() })
}

/// Only Windows needs this before decoding.
pub fn com_init() {}

impl Cover {
    /// Scaled down when it is larger.
    pub fn at_most(self, most: u32) -> Cover {
        if self.w.max(self.h) <= most {
            return self;
        }
        let Some(img) = image::RgbaImage::from_raw(self.w, self.h, self.bgra) else { return Cover { w: 1, h: 1, bgra: vec![0, 0, 0, 255] } };
        let img = image::DynamicImage::ImageRgba8(img).thumbnail(most, most).into_rgba8();
        let (w, h) = img.dimensions();
        Cover { w, h, bgra: img.into_raw() }
    }

    /// Android's pixel format.
    pub fn argb(&self) -> Vec<i32> {
        self.bgra.chunks_exact(4).map(|c| i32::from_le_bytes([c[0], c[1], c[2], 255])).collect()
    }

    pub fn from_argb(w: u32, h: u32, px: &[i32]) -> Option<Cover> {
        (w > 0 && h > 0 && px.len() == (w * h) as usize)
            .then(|| Cover { w, h, bgra: px.iter().flat_map(|p| p.to_le_bytes()).collect() })
    }

    /// Small and very blurred; stretched over the screen it becomes a soft backdrop.
    pub fn soft(&self) -> Cover {
        const N: usize = 72;
        let (w, h) = (self.w as usize, self.h as usize);
        let mut px = vec![[0f32; 3]; N * N];
        for (i, p) in px.iter_mut().enumerate() {
            let (gx, gy) = (i % N, i / N);
            let mut n = 0.0;
            for y in (gy * h / N..((gy + 1) * h / N).max(gy * h / N + 1)).step_by(2) {
                for x in (gx * w / N..((gx + 1) * w / N).max(gx * w / N + 1)).step_by(2) {
                    let c = &self.bgra[(y * w + x) * 4..];
                    (0..3).for_each(|k| p[k] += c[k] as f32);
                    n += 1.0;
                }
            }
            p.iter_mut().for_each(|v| *v /= n);
        }
        const R: isize = 5;
        for pass in 0..6 {
            let step = if pass % 2 == 0 { 1 } else { N };
            let old = px.clone();
            for (i, p) in px.iter_mut().enumerate() {
                let along = if step == 1 { i % N } else { i / N } as isize;
                let start = i as isize - along * step as isize;
                *p = [0.0; 3];
                for d in -R..=R {
                    let at = (along + d).clamp(0, N as isize - 1);
                    let c = old[(start + at * step as isize) as usize];
                    (0..3).for_each(|k| p[k] += c[k] / (2 * R + 1) as f32);
                }
            }
        }
        let bgra = px.iter().flat_map(|c| [c[0] as u8, c[1] as u8, c[2] as u8, 255]).collect();
        Cover { w: N as u32, h: N as u32, bgra }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn soft_keeps_the_colour() {
        for (w, h) in [(300, 300), (40, 25), (1, 1)] {
            let c = Cover { w, h, bgra: [10, 100, 200, 255].repeat((w * h) as usize) }.soft();
            let mid = &c.bgra[(36 * 72 + 36) * 4..][..3];
            assert!(mid.iter().zip([10i32, 100, 200]).all(|(a, b)| (*a as i32 - b).abs() <= 1), "{mid:?}");
        }
    }

    #[test]
    fn pixels_survive_the_trip() {
        let px = [0xFF112233u32 as i32, 0xFFFFFFFFu32 as i32];
        assert_eq!(Cover::from_argb(2, 1, &px).unwrap().argb(), px);
        assert!(Cover::from_argb(2, 2, &px).is_none());
    }
}
