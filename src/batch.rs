use crate::{
    color::{Calibration, Conversion, Encoding, FilmType, Method, Profile, Scan, Stock},
    geometry::{self, Aspect, Crop, Detection, FrameFormat, Point, Quad, Rotation},
    gpu::Gpu,
    input::{InputKind, Photo},
};
use anyhow::{Context, Result, anyhow, bail};
use clap::{Args, Parser, Subcommand, ValueEnum};
use image::{
    ImageEncoder,
    codecs::{jpeg::JpegEncoder, png::PngEncoder, tiff::TiffEncoder},
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    fs::{self, File},
    io::{BufReader, BufWriter, Write},
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

#[derive(Parser)]
#[command(
    version,
    about = "FilmFrame · GPU film scan converter. Run without arguments for the desktop app."
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Option<Command>,
}

#[derive(Subcommand)]
pub enum Command {
    /// Convert camera RAW, TIFF, PNG and JPEG scans in files or folders.
    Batch(BatchArgs),
}

#[derive(Args)]
pub struct BatchArgs {
    /// Input image or folder. Repeat for more input paths.
    #[arg(required = true)]
    input: Vec<PathBuf>,
    /// Destination folder. Existing files are kept and a numbered suffix is used.
    #[arg(short, long)]
    output: PathBuf,
    /// Also search subfolders.
    #[arg(long)]
    recursive: bool,
    /// Choose the input type, overriding settings.
    #[arg(long, value_enum)]
    film: Option<FilmType>,
    /// Choose the negative inversion algorithm, overriding settings.
    #[arg(long, value_enum)]
    method: Option<Method>,
    /// Choose a built-in film stock, overriding settings.
    #[arg(long, value_enum)]
    stock: Option<Stock>,
    /// Read a custom film profile JSON (linear RGB film base and density gains).
    #[arg(long)]
    profile: Option<PathBuf>,
    /// Import the shared conversion and crop settings JSON saved by the app.
    #[arg(long)]
    settings: Option<PathBuf>,
    /// Treat TIFF, PNG and JPEG as linear light. Camera RAW is always decoded to linear RGB.
    #[arg(long)]
    linear_input: bool,
    /// Disable automatic film edge crop.
    #[arg(long)]
    no_crop: bool,
    /// Inset per side as a percentage, from 0 to 18.
    #[arg(long)]
    margin: Option<f32>,
    /// Enforce a centered aspect-ratio crop without stretching.
    #[arg(long, value_enum)]
    aspect: Option<Aspect>,
    /// Rotate each exported image clockwise after cropping (degrees).
    #[arg(long, value_enum, default_value = "0")]
    rotate: Rotation,
    /// Export format. TIFF and PNG retain 16-bit RGB.
    #[arg(long, value_enum, default_value = "tiff16")]
    format: ExportFormat,
    /// Write a JSON summary with film type, crop coordinates, angle and output path.
    #[arg(long)]
    report: Option<PathBuf>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, ValueEnum)]
pub enum ExportFormat {
    #[default]
    Tiff16,
    Png16,
    Jpeg,
}

impl ExportFormat {
    pub const ALL: [Self; 3] = [Self::Tiff16, Self::Png16, Self::Jpeg];

    pub fn label(self) -> &'static str {
        match self {
            Self::Tiff16 => "TIFF · 16 位",
            Self::Png16 => "PNG · 16 位",
            Self::Jpeg => "JPEG · 8 位",
        }
    }

    fn extension(self) -> &'static str {
        match self {
            Self::Tiff16 => "tiff",
            Self::Png16 => "png",
            Self::Jpeg => "jpg",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    pub auto_crop: bool,
    pub margin: f32,
    pub aspect: Aspect,
    pub conversion: Conversion,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            auto_crop: true,
            margin: 0.0075,
            aspect: Aspect::Auto,
            conversion: Conversion::default(),
        }
    }
}

impl Settings {
    pub fn validate(&self) -> Result<()> {
        if !(0. ..=0.18).contains(&self.margin) {
            bail!("裁切内缩必须在 0–18% 之间");
        }
        self.conversion.validate()
    }
}

#[derive(Clone, Copy, Default)]
pub struct Tweaks {
    pub manual: Option<Quad>,
    pub base_pick: Option<Point>,
    pub rotation: Rotation,
}

#[derive(Clone)]
pub struct Item {
    pub path: PathBuf,
    pub tweaks: Tweaks,
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct Geometry {
    pub input: [u32; 2],
    pub detection: Detection,
    pub format: FrameFormat,
    pub quad: Quad,
    pub angle_deg: f32,
    pub corrected: bool,
    pub manual: bool,
}

pub fn geometry(
    detection: Detection,
    size: [u32; 2],
    settings: &Settings,
    tweaks: Tweaks,
) -> Geometry {
    let manual = tweaks.manual;
    let observed = manual.unwrap_or(detection.quad);
    let corrected = manual.is_some() || (settings.auto_crop && detection.found);
    let quad = if corrected { observed } else { Quad::FULL };
    Geometry {
        input: size,
        detection,
        format: geometry::identify(observed, size, detection.found || manual.is_some()),
        quad,
        angle_deg: observed.angle(size),
        corrected,
        manual: manual.is_some(),
    }
}

pub fn crop(geometry: Geometry, settings: &Settings, max_side: Option<u32>) -> Crop {
    let margin = if geometry.corrected {
        settings.margin
    } else {
        0.
    };
    Crop::new(
        geometry.quad,
        geometry.input,
        margin,
        settings.aspect,
        max_side,
    )
}

#[derive(Clone, Serialize)]
pub struct Completed {
    pub input: PathBuf,
    pub input_kind: InputKind,
    pub input_encoding: Encoding,
    pub output: PathBuf,
    pub output_size: [u32; 2],
    pub rotation_deg: u16,
    pub geometry: Geometry,
    pub calibration: Calibration,
}

pub fn process_item(
    gpu: &Gpu,
    item: &Item,
    folder: &Path,
    settings: &Settings,
    format: ExportFormat,
) -> Result<Completed> {
    let photo = Photo::open(&item.path)?;
    let mut conversion = settings.conversion.clone();
    conversion.encoding = photo.kind.encoding(conversion.encoding);
    let geometry = geometry(
        photo.analysis.detection,
        [photo.scan.width(), photo.scan.height()],
        settings,
        item.tweaks,
    );
    let sample_quad = item.tweaks.manual.unwrap_or(photo.analysis.detection.quad);
    let calibration = photo
        .analysis
        .calibrate(sample_quad, &conversion, item.tweaks.base_pick);
    let crop = crop(geometry, settings, None).rotated(item.tweaks.rotation);
    let scan = gpu.upload(&photo.scan)?;
    let result = gpu.process(&scan, crop, calibration, &conversion)?;
    let output = save_image(&result, folder, &item.path, format)?;
    Ok(Completed {
        input: item.path.clone(),
        input_kind: photo.kind,
        input_encoding: conversion.encoding,
        output,
        output_size: [crop.width, crop.height],
        rotation_deg: item.tweaks.rotation.degrees(),
        geometry,
        calibration,
    })
}

pub fn collect(paths: &[PathBuf], recursive: bool) -> Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    for path in paths {
        if path.is_dir() {
            collect_folder(path, recursive, &mut found)?;
        } else if path.is_file() && InputKind::from_path(path).is_some() {
            found.push(path.canonicalize()?);
        } else {
            bail!("找不到支持的扫描文件或目录: {}", path.display());
        }
    }
    found.sort_unstable();
    found.dedup();
    Ok(found)
}

fn collect_folder(folder: &Path, recursive: bool, found: &mut Vec<PathBuf>) -> Result<()> {
    for entry in
        fs::read_dir(folder).with_context(|| format!("无法读取目录 {}", folder.display()))?
    {
        let entry = entry?;
        let kind = entry.file_type()?;
        if kind.is_dir() && recursive {
            collect_folder(&entry.path(), recursive, found)?;
        } else if kind.is_file() {
            let path = entry.path();
            if InputKind::from_path(&path).is_some() {
                found.push(path.canonicalize()?);
            }
        }
    }
    Ok(())
}

fn save_image(image: &Scan, folder: &Path, source: &Path, format: ExportFormat) -> Result<PathBuf> {
    let stem = source.file_stem().unwrap_or_default().to_string_lossy();
    let (width, height) = image.dimensions();
    let mut temp = NamedTempFile::new_in(folder).context("无法建立输出文件")?;
    {
        let mut writer = BufWriter::new(temp.as_file_mut());
        let bytes = bytemuck::cast_slice(image.as_raw());
        match format {
            ExportFormat::Tiff16 => TiffEncoder::new(&mut writer).write_image(
                bytes,
                width,
                height,
                image::ExtendedColorType::Rgb16,
            )?,
            ExportFormat::Png16 => PngEncoder::new(&mut writer).write_image(
                bytes,
                width,
                height,
                image::ExtendedColorType::Rgb16,
            )?,
            ExportFormat::Jpeg => {
                let data: Vec<u8> = image
                    .as_raw()
                    .iter()
                    .map(|&v| ((u32::from(v) + 128) / 257) as u8)
                    .collect();
                JpegEncoder::new_with_quality(&mut writer, 95).write_image(
                    &data,
                    width,
                    height,
                    image::ExtendedColorType::Rgb8,
                )?;
            }
        }
        writer.flush()?;
    }
    for i in 1..=10_000 {
        let suffix = if i == 1 {
            String::new()
        } else {
            format!("-{i}")
        };
        let path = folder.join(format!("{stem}-positive{suffix}.{}", format.extension()));
        match temp.persist_noclobber(&path) {
            Ok(_) => return Ok(path),
            Err(error) if error.error.kind() == std::io::ErrorKind::AlreadyExists => {
                temp = error.file;
            }
            Err(error) => return Err(error.error).context("无法保存输出"),
        }
    }
    Err(anyhow!("找不到可用文件名：{}", source.display()))
}

pub fn read_json<T: DeserializeOwned>(path: &Path) -> Result<T> {
    let file = File::open(path).with_context(|| format!("无法打开 {}", path.display()))?;
    serde_json::from_reader(BufReader::new(file)).context("无法解析 JSON")
}

pub fn write_json(path: &Path, data: &impl Serialize) -> Result<()> {
    let folder = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let mut temp = NamedTempFile::new_in(folder)?;
    serde_json::to_writer_pretty(temp.as_file_mut(), data)?;
    writeln!(temp.as_file_mut())?;
    temp.persist_noclobber(path)
        .map_err(|e| e.error)
        .with_context(|| format!("无法保存 {}", path.display()))?;
    Ok(())
}

#[derive(Serialize)]
struct Failed {
    input: PathBuf,
    error: String,
}

#[derive(Serialize)]
struct Report {
    gpu: String,
    finished: Vec<Completed>,
    failed: Vec<Failed>,
}

pub fn run_cli(args: BatchArgs) -> Result<()> {
    let mut settings: Settings = args
        .settings
        .as_deref()
        .map(read_json)
        .transpose()?
        .unwrap_or_default();
    if let Some(film) = args.film {
        settings.conversion.film = film;
    }
    if let Some(method) = args.method {
        settings.conversion.method = method;
    }
    if let Some(stock) = args.stock {
        settings.conversion.stock = stock;
        settings.conversion.profile = None;
    }
    if let Some(profile) = args.profile.as_deref() {
        settings.conversion.profile = Some(read_json::<Profile>(profile)?);
    }
    if args.linear_input {
        settings.conversion.encoding = Encoding::Linear;
    }
    if args.no_crop {
        settings.auto_crop = false;
    }
    if let Some(margin) = args.margin {
        settings.margin = margin / 100.;
    }
    if let Some(aspect) = args.aspect {
        settings.aspect = aspect;
    }
    settings.validate()?;
    let files = collect(&args.input, args.recursive)?;
    if files.is_empty() {
        bail!("没有找到相机 RAW、TIFF、PNG 或 JPEG 扫描");
    }
    fs::create_dir_all(&args.output)?;
    if args.report.as_ref().is_some_and(|p| p.exists()) {
        bail!("报告文件已存在，请选择新文件名");
    }
    let gpu = Gpu::new()?;
    println!("GPU  {}", gpu.name);
    let mut report = Report {
        gpu: gpu.name.clone(),
        finished: Vec::new(),
        failed: Vec::new(),
    };
    for path in files {
        let item = Item {
            path: path.clone(),
            tweaks: Tweaks {
                rotation: args.rotate,
                ..Tweaks::default()
            },
        };
        match process_item(&gpu, &item, &args.output, &settings, args.format) {
            Ok(done) => {
                println!(
                    "✓ {}  {}  {:.3}:1  {}×{}  {}",
                    done.calibration.film.label(),
                    done.geometry.format.label,
                    done.geometry.format.long_to_short,
                    done.output_size[0],
                    done.output_size[1],
                    done.output.display()
                );
                report.finished.push(done);
            }
            Err(error) => {
                eprintln!("× {}  {error:#}", path.display());
                report.failed.push(Failed {
                    input: path,
                    error: format!("{error:#}"),
                });
            }
        }
    }
    if let Some(path) = args.report.as_deref() {
        write_json(path, &report)?;
    }
    println!(
        "完成 {} 张，失败 {} 张",
        report.finished.len(),
        report.failed.len()
    );
    if !report.failed.is_empty() {
        bail!("有扫描未能处理，详情见上方输出");
    }
    Ok(())
}
