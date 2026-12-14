//! Render the supplied portrait and a magnifier in Rust. The source PNG is
//! kept unchanged. Each representation uses its own subpixel sampling grid.
use std::{fs::File, io::BufReader, sync::OnceLock};

struct Portrait {
    rgba: Vec<u8>,
    w: usize,
    h: usize,
}
fn original() -> &'static Portrait {
    static INPUT: OnceLock<Portrait> = OnceLock::new();
    INPUT.get_or_init(|| {
        let path = std::env::var_os("ALL_PORTRAIT").expect("Set ALL_PORTRAIT to a local square RGBA PNG for --icons");
        let mut decoder = png::Decoder::new(BufReader::new(File::open(path).expect("Cannot read portrait")));
        decoder.set_limits(png::Limits { bytes: 256 << 20 });
        let mut input = decoder.read_info().unwrap();
        let mut rgba = vec![0; input.output_buffer_size().unwrap()];
        let info = input.next_frame(&mut rgba).unwrap();
        assert_eq!((info.color_type, info.bit_depth), (png::ColorType::Rgba, png::BitDepth::Eight));
        Portrait { rgba, w: info.width as usize, h: info.height as usize }
    })
}
type Color = [f32; 3];
fn mix(a: Color, b: Color, t: f32) -> Color {
    let f = t.clamp(0., 1.);
    std::array::from_fn(|i| a[i] + f * (b[i] - a[i]))
}
fn gloss(c: Color, k: f32) -> Color {
    mix(c, [255.; 3], k)
}
fn shade(c: Color, k: f32) -> Color {
    mix(c, [4., 25., 66.], k)
}
fn body(x: f32, y: f32) -> f32 {
    let a = (x - 0.5).abs() - 0.204;
    let b = (y - 0.5).abs() - 0.204;
    (a.max(0.).powf(2.55) + b.max(0.).powf(2.55)).powf(1. / 2.55) + a.max(b).min(0.) - 0.197
}

fn dog(bg: Color, x: f32, y: f32) -> Color {
    let p = original();
    let (u, v) = ((x - 0.095) / 0.765, (y - 0.137) / 0.765);
    if !(0.0..1.0).contains(&u) || !(0.0..1.0).contains(&v) {
        return bg;
    }
    let i = ((v * p.h as f32) as usize * p.w + (u * p.w as f32) as usize) * 4;
    let s = &p.rgba[i..];
    mix(bg, [s[0] as f32, s[1] as f32, s[2] as f32], s[3] as f32 / 255.)
}
fn bg(x: f32, y: f32) -> Color {
    mix([207., 246., 241.], [106., 190., 208.], 0.28 * x + 0.83 * y - 0.08)
}
fn pixel(x: f32, y: f32, small: bool) -> (Color, f32) {
    let edge = body(x, y);
    let ink = [12., 46., 59.];
    if edge > 0. {
        let shadow = body(x, y - 0.012).max(0.);
        return (ink, 0.22 * (-shadow * shadow / 0.00031).exp());
    }
    let cx = 0.441;
    let cy = 0.439;
    let (dx, dy) = (x - cx, y - cy);
    let r = dx.hypot(dy);
    let inner = if small { 0.241 } else { 0.254 };
    let outer = if small { 0.306 } else { 0.301 };
    let outline = if small { 0.016 } else { 0.009 };
    // Axis of the handle, about 45 degrees clockwise from horizontal.
    let along = (dx + dy) * std::f32::consts::FRAC_1_SQRT_2;
    let cross = (dy - dx) * std::f32::consts::FRAC_1_SQRT_2;
    let h = if small { 0.067 } else { 0.055 };
    let grip = |s: f32, t: f32| (s - s.clamp(0.352, 0.494)).hypot(t);
    let mut color = bg(x, y);
    let ds =
        (((dx - 0.003).hypot(dy - 0.015) - 0.277).abs() - 0.018).min(grip(along - 0.014, cross - 0.005) - h).max(0.);
    color = mix(color, ink, 0.42 * (-ds * ds * 2060.).exp());
    if (0.25..0.38).contains(&along) && cross.abs() < 0.033 {
        color = if cross.abs() > 0.025 { ink } else { mix([240., 249., 244.], [79., 159., 177.], cross * 19. + 0.55) }
    }
    let distance = grip(along, cross);
    if distance < h {
        let k = (cross / h + 1.) * 0.5;
        color = if distance > h - outline {
            ink
        } else {
            let base = mix([255., 203., 107.], [208., 92., 39.], k * k);
            let mut c = gloss(base, 0.64 * (-((k - 0.31) * 9.).powi(2)).exp());
            c = mix(c, ink, 0.32 * (1. - (h - outline - distance) * 140.).max(0.));
            c
        };
    }
    if r < outer {
        let angle = dy.atan2(dx);
        if r < inner {
            let ratio = r / inner;
            // The convex lens enlarges the muzzle most strongly near its centre.
            let zoom = if small {
                0.711 + 0.180 * (1. - ratio * ratio).powi(2)
            } else {
                0.680 + 0.263 * (1. - ratio * ratio).powi(2)
            };
            let (a, b) = (0.431 + dx / zoom, 0.517 + dy / zoom);
            color = dog(bg(a, b), a, b);
            color = mix(color, [71., 205., 240.], 0.02 + 0.10 * ratio.powi(4));
            color = shade(color, 0.28 * ratio.powi(12));
            let reflect = 1. - ((angle + 2.29) / 0.57).powi(4);
            let shine = (1. - ((ratio - 0.887) / 0.031).abs()).clamp(0., 1.);
            color = gloss(color, 0.79 * reflect.clamp(0., 1.) * shine);
            color = gloss(color, 0.095 * ((0.157 - (dx + 0.077).hypot(dy + 0.126)) * 320.).clamp(0., 1.));
        } else if r < inner + outline || r > outer - outline {
            color = ink;
        } else {
            let k = (r - inner - outline) / (outer - inner - 2. * outline);
            color = mix([253., 255., 247.], [113., 187., 208.], (dy + 0.03) * 3.2 + 0.16);
            color = gloss(color, 0.79 * (-((k - 0.32) * 4.).powi(2)).exp());
            color = shade(color, 0.22 * k.powi(4));
        }
    }
    color = gloss(color, 0.31 * (1. + edge * 180.).max(0.) * (1. - y));
    (color, 1.)
}
pub fn png(n: usize) -> Vec<u8> {
    let ss = if n <= 32 {
        16
    } else if n <= 128 {
        8
    } else if n <= 512 {
        5
    } else {
        3
    };
    let mut data = Vec::with_capacity(n * n * 4);
    for y in 0..n {
        for x in 0..n {
            let mut rgb = [0.; 3];
            let mut alpha = 0.;
            for i in 0..ss {
                for j in 0..ss {
                    let coord = |x: usize, i: usize| ((x * ss + i) as f32 + 0.5) / (n * ss) as f32;
                    let (color, a) = pixel(coord(x, i), coord(y, j), n <= 32);
                    for k in 0..3 {
                        rgb[k] += color[k] * a
                    }
                    alpha += a;
                }
            }
            for v in rgb {
                data.push((v / alpha.max(0.0001)).round() as u8)
            }
            data.push((255. * alpha / (ss * ss) as f32).round() as u8);
        }
    }
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, n as u32, n as u32);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut w = encoder.write_header().unwrap();
        w.write_image_data(&data).unwrap();
    }
    out
}
pub fn icns() -> Vec<u8> {
    let mut result = b"icns\0\0\0\0".to_vec();
    for (tag, size) in [
        ("icp4", 16),
        ("icp5", 32),
        ("icp6", 64),
        ("ic07", 128),
        ("ic08", 256),
        ("ic09", 512),
        ("ic10", 1024),
        ("ic11", 32),
        ("ic12", 64),
        ("ic13", 256),
        ("ic14", 512),
    ] {
        let p = png(size);
        result.extend(tag.as_bytes());
        result.extend((p.len() as u32 + 8).to_be_bytes());
        result.extend(p);
    }
    let size = result.len() as u32;
    result[4..8].copy_from_slice(&size.to_be_bytes());
    result
}
