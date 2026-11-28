use crate::color::{Analysis, Encoding, Scan};
use anyhow::{Context, Result, bail};
use flashraw::{
    CorruptionPolicy, DecodeOptions, Demosaic, FlashRaw, NoiseReduction, OutputFormat,
    RawPixelData, WhiteBalanceMode,
};
use image::ImageDecoder;
use serde::Serialize;
use std::path::Path;

pub const RASTER_EXTENSIONS: &[&str] = &["tif", "tiff", "png", "jpg", "jpeg"];
pub const RAW_EXTENSIONS: &[&str] = &[
    "arw", "sr2", "srf", "dng", "cr2", "cr3", "crw", "nef", "nrw", "raf", "rw2", "rwl", "orf",
    "pef", "srw", "3fr", "fff", "iiq", "x3f",
];
const MAX_SIDE: u32 = 16_384;
const MAX_PIXELS: u64 = 125_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum InputKind {
    Raster,
    CameraRaw,
}

impl InputKind {
    pub fn from_path(path: &Path) -> Option<Self> {
        let ext = path.extension()?.to_str()?;
        if RAW_EXTENSIONS
            .iter()
            .any(|raw| raw.eq_ignore_ascii_case(ext))
        {
            Some(Self::CameraRaw)
        } else if RASTER_EXTENSIONS
            .iter()
            .any(|raster| raster.eq_ignore_ascii_case(ext))
        {
            Some(Self::Raster)
        } else {
            None
        }
    }

    pub fn encoding(self, raster_encoding: Encoding) -> Encoding {
        match self {
            Self::Raster => raster_encoding,
            Self::CameraRaw => Encoding::Linear,
        }
    }
}

pub struct Photo {
    pub scan: Scan,
    pub analysis: Analysis,
    pub kind: InputKind,
}

impl Photo {
    pub fn open(path: &Path) -> Result<Self> {
        let kind = InputKind::from_path(path).context("不支持的扫描文件扩展名")?;
        let (scan, native_mono) = match kind {
            InputKind::Raster => open_raster(path)?,
            InputKind::CameraRaw => (open_raw(path)?, false),
        };
        let analysis = Analysis::new(&scan, native_mono, kind.encoding(Encoding::Srgb));
        Ok(Self {
            scan,
            analysis,
            kind,
        })
    }
}

fn check_size(width: u32, height: u32) -> Result<()> {
    if width == 0
        || height == 0
        || width.max(height) > MAX_SIDE
        || u64::from(width) * u64::from(height) > MAX_PIXELS
    {
        bail!("扫描尺寸超出支持范围（边长 16384、总像素 1.25 亿）");
    }
    Ok(())
}

fn open_raster(path: &Path) -> Result<(Scan, bool)> {
    let mut reader = image::ImageReader::open(path)?.with_guessed_format()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    limits.max_alloc = Some(1536 * 1024 * 1024);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().context("无法读取图像格式")?;
    let (width, height) = decoder.dimensions();
    check_size(width, height)?;
    let orientation = decoder.orientation().context("无法读取图像方向")?;
    let mut original = image::DynamicImage::from_decoder(decoder).context("解码扫描失败")?;
    original.apply_orientation(orientation);
    let native_mono = original.color().channel_count() <= 2;
    Ok((original.into_rgb16(), native_mono))
}

fn open_raw(path: &Path) -> Result<Scan> {
    let raw = FlashRaw::open_path(path).context("无法打开相机 RAW")?;
    let metadata = raw.metadata();
    check_size(metadata.width, metadata.height)?;
    let frame = raw
        .decode(DecodeOptions {
            output: OutputFormat::LinearRgb16,
            demosaic: Demosaic::Auto,
            noise_reduction: NoiseReduction::Off,
            // Fixed daylight balance avoids running camera auto white balance again on the mask.
            white_balance: WhiteBalanceMode::Daylight,
            preview_fallback: false,
            corruption_policy: CorruptionPolicy::Strict,
            limits: flashraw::Limits::default()
                .with_max_dimension(MAX_SIDE)
                .with_max_samples(MAX_PIXELS * 3),
            ..Default::default()
        })
        .with_context(|| format!("无法解码相机 RAW（{}）", metadata.camera()))?;
    let (width, height) = (frame.width(), frame.height());
    check_size(width, height)?;
    let RawPixelData::U16(samples) = frame.data else {
        bail!("RAW 解码器返回了非 16 位像素");
    };
    let scan = Scan::from_raw(width, height, samples).context("RAW 解码后的像素尺寸不符")?;
    // FlashRaw leaves linear pixels in sensor orientation and carries the transform separately.
    let mut oriented = image::DynamicImage::ImageRgb16(scan);
    if let Some(orientation) =
        image::metadata::Orientation::from_exif(frame.orientation.exif() as u8)
    {
        oriented.apply_orientation(orientation);
    }
    Ok(oriented.into_rgb16())
}
