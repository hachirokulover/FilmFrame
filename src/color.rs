use crate::geometry::{self, Detection, Point, Quad};
use anyhow::{Result, bail};
use clap::ValueEnum;
use image::{ImageBuffer, Rgb, RgbImage, imageops};
use serde::{Deserialize, Serialize};

pub type Scan = ImageBuffer<Rgb<u16>, Vec<u16>>;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize, ValueEnum)]
#[serde(rename_all = "kebab-case")]
pub enum FilmType {
    #[default]
    Auto,
    Color,
    Mono,
    Positive,
}

impl FilmType {
    pub const ALL: [Self; 4] = [Self::Auto, Self::Color, Self::Mono, Self::Positive];
    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "自动判别",
            Self::Color => "彩色负片",
            Self::Mono => "黑白负片",
            Self::Positive => "已反相 / 正片",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize, ValueEnum)]
#[serde(rename_all = "kebab-case")]
pub enum Method {
    #[default]
    Negadoctor,
    Density,
    Linear,
}

impl Method {
    pub const ALL: [Self; 3] = [Self::Negadoctor, Self::Density, Self::Linear];
    pub fn label(self) -> &'static str {
        match self {
            Self::Negadoctor => "Negadoctor · 模拟相纸",
            Self::Density => "对数密度 · 通用",
            Self::Linear => "线性反相 · 通用",
        }
    }

    pub fn index(self) -> u32 {
        match self {
            Self::Negadoctor => 0,
            Self::Density => 1,
            Self::Linear => 2,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize, ValueEnum)]
#[serde(rename_all = "kebab-case")]
pub enum Stock {
    #[default]
    Auto,
    Portra160,
    Portra400,
    Gold200,
    Ektar100,
    Ultramax400,
    Fuji400,
    Cinestill800t,
}

impl Stock {
    pub const ALL: [Self; 8] = [
        Self::Auto,
        Self::Portra160,
        Self::Portra400,
        Self::Gold200,
        Self::Ektar100,
        Self::Ultramax400,
        Self::Fuji400,
        Self::Cinestill800t,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "通用 · 自动估计片基",
            Self::Portra160 => "Kodak Portra 160",
            Self::Portra400 => "Kodak Portra 400",
            Self::Gold200 => "Kodak Gold 200",
            Self::Ektar100 => "Kodak Ektar 100",
            Self::Ultramax400 => "Kodak UltraMax 400",
            Self::Fuji400 => "Fujifilm 400",
            Self::Cinestill800t => "CineStill 800T",
        }
    }

    // Relative linear transmissions and density gains. These are starting points for adjustment.
    fn values(self) -> Option<([f32; 3], [f32; 3])> {
        Some(match self {
            Self::Auto => return None,
            Self::Portra160 => ([1., 0.50, 0.29], [1.00, 0.99, 1.03]),
            Self::Portra400 => ([1., 0.46, 0.26], [1.00, 1.02, 1.04]),
            Self::Gold200 => ([1., 0.45, 0.23], [1.03, 1.00, 0.98]),
            Self::Ektar100 => ([1., 0.52, 0.29], [1.03, 0.98, 1.01]),
            Self::Ultramax400 => ([1., 0.43, 0.24], [1.01, 1.03, 0.98]),
            Self::Fuji400 => ([1., 0.50, 0.31], [0.99, 1.02, 1.03]),
            Self::Cinestill800t => ([1., 0.55, 0.37], [0.98, 1.01, 1.05]),
        })
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    pub name: String,
    pub base_linear_rgb: [f32; 3],
    #[serde(default = "unit_rgb")]
    pub density_gain: [f32; 3],
}

fn unit_rgb() -> [f32; 3] {
    [1.; 3]
}

impl Profile {
    pub fn validate(&self) -> Result<()> {
        if self.name.trim().is_empty() {
            bail!("胶片预设需要名称");
        }
        if !self
            .base_linear_rgb
            .iter()
            .all(|v| (0.0001..=1.).contains(v))
        {
            bail!("base_linear_rgb 的三个分量必须在 0.0001–1 之间");
        }
        if !self.density_gain.iter().all(|v| (0.25..=4.).contains(v)) {
            bail!("density_gain 的三个分量必须在 0.25–4 之间");
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Encoding {
    #[default]
    Srgb,
    Linear,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Curve {
    #[default]
    Standard,
    Soft,
    Strong,
    Flat,
}

impl Curve {
    pub const ALL: [Self; 4] = [Self::Standard, Self::Soft, Self::Strong, Self::Flat];
    pub fn label(self) -> &'static str {
        match self {
            Self::Standard => "标准",
            Self::Soft => "柔和",
            Self::Strong => "高反差",
            Self::Flat => "平坦",
        }
    }

    pub fn index(self) -> u32 {
        match self {
            Self::Standard => 0,
            Self::Soft => 1,
            Self::Strong => 2,
            Self::Flat => 3,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Post {
    pub curve: Curve,
    pub exposure: f32,
    pub brightness: f32,
    pub contrast: f32,
    pub lights: f32,
    pub darks: f32,
    pub whites: f32,
    pub blacks: f32,
    pub glow: f32,
    pub fade: f32,
    pub white_clip: f32,
    pub black_clip: f32,
    pub soft_highs: bool,
    pub soft_lows: bool,
    pub saturation: f32,
    pub sharpen: f32,
    pub temperature: [f32; 4],
    pub tint: [f32; 4],
}

impl Default for Post {
    fn default() -> Self {
        Self {
            curve: Curve::Standard,
            exposure: 0.,
            brightness: 0.,
            contrast: 0.,
            lights: 0.,
            darks: 0.,
            whites: 0.,
            blacks: 0.,
            glow: 0.,
            fade: 0.,
            white_clip: 0.,
            black_clip: 0.,
            soft_highs: false,
            soft_lows: false,
            saturation: 0.,
            sharpen: 0.,
            temperature: [0.; 4],
            tint: [0.; 4],
        }
    }
}

impl Post {
    fn validate(&self) -> Result<()> {
        let signed = [
            self.brightness,
            self.contrast,
            self.lights,
            self.darks,
            self.whites,
            self.blacks,
            self.saturation,
        ];
        if signed
            .iter()
            .chain(&self.temperature)
            .chain(&self.tint)
            .any(|v| !(-1. ..=1.).contains(v))
            || !(-4. ..=4.).contains(&self.exposure)
            || [self.glow, self.fade, self.sharpen]
                .iter()
                .any(|v| !(0. ..=1.).contains(v))
            || [self.white_clip, self.black_clip]
                .iter()
                .any(|v| !(0. ..=0.2).contains(v))
        {
            bail!("后处理参数超出允许范围");
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Conversion {
    pub film: FilmType,
    pub method: Method,
    pub stock: Stock,
    pub encoding: Encoding,
    pub profile: Option<Profile>,
    pub post: Post,
}

impl Conversion {
    pub fn validate(&self) -> Result<()> {
        if let Some(profile) = &self.profile {
            profile.validate()?;
        }
        self.post.validate()
    }
}

pub fn decode(value: f32, encoding: Encoding) -> f32 {
    match encoding {
        Encoding::Linear => value,
        Encoding::Srgb if value <= 0.04045 => value / 12.92,
        Encoding::Srgb => ((value + 0.055) / 1.055).powf(2.4),
    }
}

fn display_value(value: f32, encoding: Encoding) -> f32 {
    match encoding {
        Encoding::Srgb => value,
        Encoding::Linear if value <= 0.0031308 => 12.92 * value,
        Encoding::Linear => 1.055 * value.powf(1. / 2.4) - 0.055,
    }
}

fn luma(rgb: [f32; 3]) -> f32 {
    0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2]
}

pub struct Analysis {
    width: usize,
    height: usize,
    rgb: Vec<[f32; 3]>,
    native_mono: bool,
    pub detection: Detection,
}

impl Analysis {
    pub fn new(image: &Scan, native_mono: bool, edge_encoding: Encoding) -> Self {
        let proxy = resize(image, 1100);
        let (width, height) = proxy.dimensions();
        let rgb: Vec<_> = proxy
            .pixels()
            .map(|p| p.0.map(|v| v as f32 / 65535.))
            .collect();
        // Edge thresholds use display-space contrast. Calibration still samples the original values.
        let edge_rgb;
        let edges = if edge_encoding == Encoding::Linear {
            edge_rgb = rgb
                .iter()
                .map(|pixel| pixel.map(|v| display_value(v, edge_encoding)))
                .collect::<Vec<_>>();
            &edge_rgb
        } else {
            &rgb
        };
        let detection = geometry::detect(edges, width as usize, height as usize);
        Self {
            width: width as usize,
            height: height as usize,
            rgb,
            native_mono,
            detection,
        }
    }

    fn sample(&self, point: Point) -> Option<[f32; 3]> {
        if !(0. ..1.).contains(&point.x) || !(0. ..1.).contains(&point.y) {
            return None;
        }
        let x = (point.x * self.width as f32) as usize;
        let y = (point.y * self.height as f32) as usize;
        self.rgb.get(y * self.width + x).copied()
    }

    fn patch(&self, point: Point, encoding: Encoding) -> Option<[f32; 3]> {
        self.sample(point)?;
        let mut sum = [0.; 3];
        let mut count = 0.;
        for y in -3..=3 {
            for x in -3..=3 {
                let at = Point::new(
                    point.x + x as f32 / self.width as f32,
                    point.y + y as f32 / self.height as f32,
                );
                if let Some(pixel) = self.sample(at) {
                    for ch in 0..3 {
                        sum[ch] += decode(pixel[ch], encoding);
                    }
                    count += 1.;
                }
            }
        }
        Some(sum.map(|v| (v / count).max(0.0001)))
    }

    fn inside(&self, quad: Quad, encoding: Encoding) -> Vec<[f32; 3]> {
        let project = quad.project();
        let mut rgb = Vec::with_capacity(4096);
        for y in 0..64 {
            for x in 0..64 {
                let u = 0.022 + 0.956 * (x as f32 + 0.5) / 64.;
                let v = 0.022 + 0.956 * (y as f32 + 0.5) / 64.;
                if let Some(p) = self.sample(project.map(u, v)) {
                    rgb.push(p.map(|v| decode(v, encoding)));
                }
            }
        }
        rgb
    }

    fn border(
        &self,
        quad: Quad,
        encoding: Encoding,
        bright: [f32; 3],
        film: FilmType,
    ) -> Option<[f32; 3]> {
        let matrix = quad.project();
        let reference = chroma(bright);
        let mut groups = Vec::new();
        for side in 0..4 {
            let mut samples = Vec::new();
            for j in 0..32 {
                let q = 0.13 + 0.74 * (j as f32 + 0.5) / 32.;
                for delta in [0.005, 0.010, 0.017] {
                    let (u, v) = match side {
                        0 => (q, -delta),
                        1 => (1. + delta, q),
                        2 => (q, 1. + delta),
                        _ => (-delta, q),
                    };
                    if let Some(rgb) = self.sample(matrix.map(u, v)) {
                        let pixel = rgb.map(|v| decode(v, encoding));
                        let ratios = chroma(pixel);
                        let plate_white = pixel.iter().all(|v| *v > 0.91);
                        let agreement =
                            (ratios[0] - reference[0]).abs() + (ratios[1] - reference[1]).abs();
                        let orange = ratios[0] > 0.19 && ratios[1] < -0.18;
                        let check_color = match film {
                            FilmType::Color if reference[0] > 0.18 && reference[1] < -0.17 => {
                                orange
                            }
                            FilmType::Color => agreement < 0.52,
                            _ => agreement < 0.32,
                        };
                        if !plate_white && check_color && luma(pixel) >= luma(bright) * 0.74 {
                            samples.push(pixel);
                        }
                    }
                }
            }
            if samples.len() >= 22 {
                let midpoint = quantile_rgb(&samples, 0.50);
                let dark = quantile_rgb(&samples, 0.15);
                let light = quantile_rgb(&samples, 0.85);
                if luma(light) - luma(dark) < (0.06 + luma(midpoint) * 0.17) {
                    groups.push(midpoint);
                }
            }
        }
        if groups.is_empty() {
            return None;
        }
        let center = quantile_rgb(&groups, 0.5);
        Some(center)
    }

    pub fn calibrate(
        &self,
        quad: Quad,
        settings: &Conversion,
        base_pick: Option<Point>,
    ) -> Calibration {
        if settings.film == FilmType::Positive {
            return Calibration {
                film: FilmType::Positive,
                base: [1.; 3],
                low: [0.; 3],
                high: [1.; 3],
                gain: [1.; 3],
                base_source: BaseSource::None,
            };
        }
        let mut samples = self.inside(quad, settings.encoding);
        samples.sort_unstable_by(|a, b| luma(*a).total_cmp(&luma(*b)));
        let start = samples.len() * 94 / 100;
        let end = (samples.len() * 99 / 100).max(start + 1).min(samples.len());
        let bright = quantile_rgb(&samples[start..end], 0.5);
        let profile_selected = settings.profile.is_some() || settings.stock != Stock::Auto;
        let film = match settings.film {
            FilmType::Auto
                if self.native_mono
                    || samples
                        .iter()
                        .all(|p| (p[0] - p[1]).abs() < 0.0001 && (p[1] - p[2]).abs() < 0.0001) =>
            {
                FilmType::Mono
            }
            FilmType::Auto if profile_selected => FilmType::Color,
            FilmType::Auto => film_type(&samples, bright),
            selected => selected,
        };
        let sampled = base_pick.and_then(|point| self.patch(point, settings.encoding));
        let border = if self.detection.found || quad != Quad::FULL {
            self.border(quad, settings.encoding, bright, film)
        } else {
            None
        };
        let (mut base, gain, base_source) = if film == FilmType::Mono {
            let (base, source) = sampled
                .map(|b| (b, BaseSource::Sample))
                .or_else(|| border.map(|b| (b, BaseSource::Border)))
                .unwrap_or((bright.map(|v| v * 1.05), BaseSource::Image));
            ([luma(base); 3], [1.; 3], source)
        } else if let Some(base) = sampled {
            let gain = settings
                .profile
                .as_ref()
                .map(|p| p.density_gain)
                .or_else(|| settings.stock.values().map(|(_, gain)| gain))
                .unwrap_or([1.; 3]);
            (base, gain, BaseSource::Sample)
        } else if let Some(profile) = &settings.profile {
            (
                profile.base_linear_rgb,
                profile.density_gain,
                BaseSource::Profile,
            )
        } else if let Some((prior, gain)) = settings.stock.values() {
            let anchor = border.unwrap_or(bright);
            let strength = if border.is_some() { 0.28 } else { 0.76 };
            let base = std::array::from_fn(|ch| {
                let normalized = (anchor[ch] / anchor[0].max(0.0001)).max(0.0001);
                anchor[0].max(0.002) * normalized.powf(1. - strength) * prior[ch].powf(strength)
            });
            (base, gain, BaseSource::Stock)
        } else if let Some(base) = border {
            (base, [1.; 3], BaseSource::Border)
        } else {
            (bright.map(|v| v * 1.05), [1.; 3], BaseSource::Image)
        };
        base = base.map(|v| v.clamp(0.0001, 1.));
        let mut signals: [Vec<f32>; 3] = std::array::from_fn(|_| Vec::with_capacity(samples.len()));
        for mut sample in samples {
            if film == FilmType::Mono {
                sample = [luma(sample); 3];
            }
            for ch in 0..3 {
                signals[ch].push(signal(settings.method, sample[ch], base[ch], gain[ch]));
            }
        }
        let shadow: [f32; 3] = std::array::from_fn(|ch| quantile(&mut signals[ch], 0.008));
        let white: [f32; 3] = std::array::from_fn(|ch| quantile(&mut signals[ch], 0.992));
        let shared_black = luma(shadow);
        let shared_white = luma(white);
        let confidence = match base_source {
            BaseSource::Sample | BaseSource::Profile => 0.79,
            BaseSource::Border | BaseSource::Stock => 0.58,
            _ => 0.18,
        };
        let low = std::array::from_fn(|ch| {
            shadow[ch] * (1. - confidence) + shared_black.min(0.035) * confidence
        });
        let high = std::array::from_fn(|ch| {
            (white[ch] * (1. - confidence * 0.63) + shared_white * (confidence * 0.63))
                .max(low[ch] + 0.035)
        });
        Calibration {
            film,
            base,
            low,
            high,
            gain,
            base_source,
        }
    }
}

fn chroma(rgb: [f32; 3]) -> [f32; 2] {
    let [r, g, b] = rgb.map(|v| (v + 0.0015).log2());
    [r - g, b - g]
}

fn film_type(samples: &[[f32; 3]], bright: [f32; 3]) -> FilmType {
    let bright_ratios = chroma(bright);
    let mut red = Vec::new();
    let mut blue = Vec::new();
    let mut orange_count = 0;
    for &rgb in samples {
        if luma(rgb) < 0.009 || rgb.iter().all(|v| *v > 0.97) {
            continue;
        }
        let [r, b] = chroma(rgb);
        if r > 0.28 && b < -0.23 {
            orange_count += 1;
        }
        red.push(r);
        blue.push(b);
    }
    let width = |v: &mut [f32]| quantile(v, 0.90) - quantile(v, 0.10);
    if (bright_ratios[0] > 0.28 && bright_ratios[1] < -0.28 && orange_count * 2 > red.len())
        || width(&mut red) > 0.25
        || width(&mut blue) > 0.28
    {
        FilmType::Color
    } else {
        FilmType::Mono
    }
}

fn quantile(values: &mut [f32], q: f32) -> f32 {
    if values.is_empty() {
        return 0.;
    }
    let index = ((values.len() - 1) as f32 * q).round() as usize;
    *values.select_nth_unstable_by(index, f32::total_cmp).1
}

fn quantile_rgb(values: &[[f32; 3]], q: f32) -> [f32; 3] {
    std::array::from_fn(|ch| quantile(&mut values.iter().map(|r| r[ch]).collect::<Vec<_>>(), q))
}

fn signal(method: Method, transmission: f32, base: f32, gain: f32) -> f32 {
    let ratio = (transmission / base).max(0.000015);
    let density = -ratio.log2() * gain;
    match method {
        Method::Negadoctor => 1. - (-density * 0.70).exp2(),
        Method::Density => density * 0.25,
        Method::Linear => (1. - ratio) * gain,
    }
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum BaseSource {
    None,
    Image,
    Border,
    Stock,
    Profile,
    Sample,
}

impl BaseSource {
    pub fn label(self) -> &'static str {
        match self {
            Self::None => "无需片基",
            Self::Image => "画面估计",
            Self::Border => "片边取样",
            Self::Stock => "内置胶卷预设",
            Self::Profile => "导入片基预设",
            Self::Sample => "手动取样",
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct Calibration {
    pub film: FilmType,
    pub base: [f32; 3],
    pub low: [f32; 3],
    pub high: [f32; 3],
    pub gain: [f32; 3],
    pub base_source: BaseSource,
}

pub fn resize(image: &Scan, max_side: u32) -> Scan {
    let (width, height) = image.dimensions();
    let scale = (max_side as f64 / width.max(height) as f64).min(1.);
    if scale == 1. {
        return image.clone();
    }
    imageops::resize(
        image,
        (width as f64 * scale).round().max(1.) as u32,
        (height as f64 * scale).round().max(1.) as u32,
        imageops::FilterType::Triangle,
    )
}

pub fn to_preview(image: &Scan, encoding: Encoding) -> RgbImage {
    ImageBuffer::from_fn(image.width(), image.height(), |x, y| {
        Rgb(image.get_pixel(x, y).0.map(|v| {
            let normalized = v as f32 / 65535.;
            let display = display_value(normalized, encoding);
            (display * 255.).round() as u8
        }))
    })
}
