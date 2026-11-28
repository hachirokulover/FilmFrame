use crate::{
    batch::{self, Completed, ExportFormat, Geometry, Item, Settings, Tweaks},
    color::{self, Calibration, Curve, Encoding, FilmType, Method, Profile, Stock},
    geometry::{Aspect, Detection, Point, Quad, Rotation},
    gpu::{Gpu, GpuScan},
    input::{InputKind, Photo, RASTER_EXTENSIONS, RAW_EXTENSIONS},
    preview::{self, Navigation, Pane, PlacedPhoto},
};
use anyhow::{Context, Result};
use eframe::egui::{
    self, Color32, ColorImage, FontFamily, FontId, Rect, Response, RichText, Sense, Stroke,
    TextureHandle, Vec2,
};
use image::RgbImage;
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender},
    },
};

const AMBER: Color32 = Color32::from_rgb(231, 171, 112);
const TEXT: Color32 = Color32::from_rgb(239, 234, 225);
const MUTED: Color32 = Color32::from_rgb(164, 161, 155);
const PANEL: Color32 = Color32::from_rgb(33, 36, 39);
const CANVAS: Color32 = Color32::from_rgb(18, 20, 22);

pub fn run() -> Result<()> {
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../assets/filmframe.png"))
        .context("无法载入 FilmFrame 图标")?;
    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1370., 850.])
            .with_min_inner_size([996., 640.])
            .with_icon(icon),
        ..Default::default()
    };
    eframe::run_native(
        "FilmFrame · 胶片扫描工作台",
        options,
        Box::new(|cc| {
            style(&cc.egui_ctx);
            Ok(Box::new(Desk::new(cc)))
        }),
    )
    .map_err(|error| anyhow::anyhow!("{error}"))
}

fn style(ctx: &egui::Context) {
    ctx.set_theme(egui::ThemePreference::Dark);
    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = egui::vec2(8., 8.);
    style.spacing.button_padding = egui::vec2(11., 6.);
    style.spacing.slider_width = 155.;
    style.visuals = egui::Visuals::dark();
    style.visuals.panel_fill = PANEL;
    style.visuals.window_fill = PANEL;
    style.visuals.override_text_color = Some(TEXT);
    style.visuals.selection.bg_fill = Color32::from_rgb(91, 62, 42);
    style.visuals.selection.stroke = Stroke::new(1_f32, AMBER);
    style.visuals.widgets.inactive.bg_fill = Color32::from_rgb(48, 51, 54);
    style.visuals.widgets.hovered.bg_fill = Color32::from_rgb(65, 65, 65);
    style.visuals.widgets.active.bg_fill = Color32::from_rgb(95, 67, 47);
    style.visuals.widgets.inactive.fg_stroke.color = TEXT;
    style.text_styles.insert(
        egui::TextStyle::Body,
        FontId::new(15., FontFamily::Proportional),
    );
    style.text_styles.insert(
        egui::TextStyle::Button,
        FontId::new(14., FontFamily::Proportional),
    );
    ctx.set_style_of(egui::Theme::Dark, style);

    let mut candidates = Vec::new();
    if let Some(windows) = std::env::var_os("WINDIR") {
        let root = PathBuf::from(windows).join("Fonts");
        candidates.extend([root.join("msyh.ttc"), root.join("simhei.ttf")]);
    }
    candidates.extend(
        [
            "/System/Library/Fonts/PingFang.ttc",
            "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
            "/usr/share/fonts/truetype/wqy/wqy-zenhei.ttc",
        ]
        .map(PathBuf::from),
    );
    if let Some(bytes) = candidates
        .into_iter()
        .find_map(|path| std::fs::read(path).ok())
    {
        let mut fonts = egui::FontDefinitions::default();
        fonts
            .font_data
            .insert("cjk".into(), Arc::new(egui::FontData::from_owned(bytes)));
        for family in [FontFamily::Proportional, FontFamily::Monospace] {
            fonts.families.entry(family).or_default().push("cjk".into());
        }
        ctx.set_fonts(fonts);
    }
}

enum Work {
    Open(PathBuf),
    Preview {
        path: PathBuf,
        version: u64,
        settings: Settings,
        tweaks: Tweaks,
    },
    Export {
        items: Vec<Item>,
        folder: PathBuf,
        settings: Settings,
        format: ExportFormat,
        cancel: Arc<AtomicBool>,
    },
}

enum Reply {
    Device(Result<String, String>),
    Open(PathBuf, Result<PreviewSource, String>),
    Preview {
        path: PathBuf,
        version: u64,
        result: Result<PreviewResult, String>,
    },
    Exported(PathBuf, Result<Completed, String>),
    ExportDone {
        cancelled: bool,
        folder: PathBuf,
    },
}

struct PreviewSource {
    original: RgbImage,
    original_linear: Option<RgbImage>,
    kind: InputKind,
    detection: Detection,
    size: [u32; 2],
}

struct PreviewResult {
    processed: RgbImage,
    calibration: Calibration,
}

struct OpenPhoto {
    path: PathBuf,
    kind: InputKind,
    size: [u32; 2],
    analysis: color::Analysis,
    scan: Option<GpuScan>,
}

fn worker(input: Receiver<Work>, output: Sender<Reply>, ctx: egui::Context) {
    let gpu = Gpu::new().map_err(|e| format!("{e:#}"));
    let send = |message| {
        let _ = output.send(message);
        ctx.request_repaint();
    };
    send(Reply::Device(
        gpu.as_ref()
            .map(|gpu| gpu.name.clone())
            .map_err(String::clone),
    ));
    let mut open: Option<OpenPhoto> = None;
    while let Ok(work) = input.recv() {
        match work {
            Work::Open(path) => {
                open = None;
                let result = Photo::open(&path)
                    .map(|photo| {
                        let proxy = color::resize(&photo.scan, preview::MAX_SIDE);
                        let original =
                            color::to_preview(&proxy, photo.kind.encoding(Encoding::Srgb));
                        let original_linear = (photo.kind == InputKind::Raster)
                            .then(|| color::to_preview(&proxy, Encoding::Linear));
                        let size = [photo.scan.width(), photo.scan.height()];
                        let detection = photo.analysis.detection;
                        let scan = gpu.as_ref().ok().and_then(|gpu| gpu.upload(&proxy).ok());
                        open = Some(OpenPhoto {
                            path: path.clone(),
                            kind: photo.kind,
                            size,
                            analysis: photo.analysis,
                            scan,
                        });
                        PreviewSource {
                            original,
                            original_linear,
                            kind: photo.kind,
                            detection,
                            size,
                        }
                    })
                    .map_err(|e| format!("{e:#}"));
                send(Reply::Open(path, result));
            }
            Work::Preview {
                path,
                version,
                settings,
                tweaks,
            } => {
                let result = (|| -> Result<PreviewResult> {
                    let gpu = gpu.as_ref().map_err(|error| anyhow::anyhow!("{error}"))?;
                    let open = open
                        .as_ref()
                        .filter(|photo| photo.path == path)
                        .ok_or_else(|| anyhow::anyhow!("扫描尚未载入"))?;
                    let scan = open
                        .scan
                        .as_ref()
                        .ok_or_else(|| anyhow::anyhow!("无法上传扫描预览"))?;
                    let geometry =
                        batch::geometry(open.analysis.detection, open.size, &settings, tweaks);
                    let crop = batch::crop(geometry, &settings, Some(preview::MAX_SIDE));
                    let quad = tweaks.manual.unwrap_or(open.analysis.detection.quad);
                    let mut conversion = settings.conversion;
                    conversion.encoding = open.kind.encoding(conversion.encoding);
                    let calibration = open.analysis.calibrate(quad, &conversion, tweaks.base_pick);
                    let image = gpu.process(scan, crop, calibration, &conversion)?;
                    Ok(PreviewResult {
                        processed: color::to_preview(&image, Encoding::Srgb),
                        calibration,
                    })
                })()
                .map_err(|e| format!("{e:#}"));
                send(Reply::Preview {
                    path,
                    version,
                    result,
                });
            }
            Work::Export {
                items,
                folder,
                settings,
                format,
                cancel,
            } => {
                let mut cancelled = false;
                for item in items {
                    if cancel.load(Ordering::Relaxed) {
                        cancelled = true;
                        break;
                    }
                    let result = match gpu.as_ref() {
                        Ok(gpu) => batch::process_item(gpu, &item, &folder, &settings, format)
                            .map_err(|e| format!("{e:#}")),
                        Err(error) => Err(error.clone()),
                    };
                    send(Reply::Exported(item.path, result));
                }
                send(Reply::ExportDone { cancelled, folder });
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Convert,
    Adjust,
    Crop,
}

#[derive(Clone, Copy, PartialEq)]
enum View {
    Before,
    After,
    Compare,
}

#[derive(Clone, Copy, PartialEq)]
enum Tool {
    None,
    Crop,
    Base,
}

struct QueueItem {
    item: Item,
    outcome: Option<Result<Completed, String>>,
}

struct Loaded {
    original: TextureHandle,
    original_linear: Option<TextureHandle>,
    kind: InputKind,
    after: Option<TextureHandle>,
    detection: Detection,
    size: [u32; 2],
    calibration: Option<Calibration>,
}

struct Export {
    cancel: Arc<AtomicBool>,
    total: usize,
    done: usize,
    errors: usize,
}

struct Desk {
    input: Sender<Work>,
    replies: Receiver<Reply>,
    items: Vec<QueueItem>,
    selected: Option<usize>,
    pending_open: Option<PathBuf>,
    loaded: Option<Loaded>,
    revision: u64,
    last_requested: u64,
    previewing: Option<u64>,
    tab: Tab,
    view: View,
    navigation: Navigation,
    tool: Tool,
    zone: usize,
    settings: Settings,
    format: ExportFormat,
    gpu: Option<String>,
    status: String,
    problem: bool,
    export: Option<Export>,
}

impl Desk {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let (input, work) = mpsc::channel();
        let (output, replies) = mpsc::channel();
        let ctx = cc.egui_ctx.clone();
        std::thread::spawn(move || worker(work, output, ctx));
        Self {
            input,
            replies,
            items: Vec::new(),
            selected: None,
            pending_open: None,
            loaded: None,
            revision: 1,
            last_requested: 0,
            previewing: None,
            tab: Tab::Convert,
            view: View::After,
            navigation: Navigation::default(),
            tool: Tool::None,
            zone: 0,
            settings: Settings::default(),
            format: ExportFormat::default(),
            gpu: None,
            status: "正在连接 GPU…".into(),
            problem: false,
            export: None,
        }
    }

    fn notify(&mut self, message: impl Into<String>, problem: bool) {
        self.status = message.into();
        self.problem = problem;
    }

    fn selected_path(&self) -> Option<&PathBuf> {
        self.selected.map(|index| &self.items[index].item.path)
    }

    fn select(&mut self, index: Option<usize>) {
        if self.selected == index {
            return;
        }
        self.selected = index;
        self.loaded = None;
        self.navigation = Navigation::default();
        self.tool = Tool::None;
        self.revision += 1;
    }

    fn enqueue(&mut self, paths: &[PathBuf]) {
        match batch::collect(paths, false) {
            Ok(files) => {
                let mut added = 0;
                for path in files {
                    if self.items.iter().any(|item| item.item.path == path) {
                        continue;
                    }
                    self.items.push(QueueItem {
                        item: Item {
                            path,
                            tweaks: Tweaks::default(),
                        },
                        outcome: None,
                    });
                    added += 1;
                }
                if self.selected.is_none() && !self.items.is_empty() {
                    self.select(Some(0));
                }
                let status = if added > 0 {
                    format!("已添加 {added} 张扫描")
                } else {
                    "没有新增扫描".into()
                };
                self.notify(status, false);
            }
            Err(error) => self.notify(format!("{error:#}"), true),
        }
    }

    fn load_selected(&mut self) {
        if self.loaded.is_some() || self.pending_open.is_some() || self.export.is_some() {
            return;
        }
        let Some(path) = self.selected_path().cloned() else {
            return;
        };
        if self.input.send(Work::Open(path.clone())).is_ok() {
            self.pending_open = Some(path);
        }
    }

    fn request_preview(&mut self) {
        if self.last_requested == self.revision
            || self.previewing.is_some()
            || self.loaded.is_none()
            || self.gpu.is_none()
            || self.export.is_some()
        {
            return;
        }
        let Some(index) = self.selected else {
            return;
        };
        let item = &self.items[index].item;
        let work = Work::Preview {
            path: item.path.clone(),
            version: self.revision,
            settings: self.settings.clone(),
            tweaks: item.tweaks,
        };
        if self.input.send(work).is_ok() {
            self.last_requested = self.revision;
            self.previewing = Some(self.revision);
        }
    }

    fn receive(&mut self, ctx: &egui::Context) {
        while let Ok(reply) = self.replies.try_recv() {
            match reply {
                Reply::Device(Ok(name)) => {
                    self.gpu = Some(name);
                    self.notify("已连接 GPU", false);
                }
                Reply::Device(Err(error)) => self.notify(error, true),
                Reply::Open(path, result) => {
                    self.pending_open = None;
                    if self.selected_path() != Some(&path) {
                        continue;
                    }
                    match result {
                        Ok(source) => {
                            self.loaded = Some(Loaded {
                                original: texture(ctx, "Original", &source.original),
                                original_linear: source
                                    .original_linear
                                    .as_ref()
                                    .map(|image| texture(ctx, "Linear original", image)),
                                kind: source.kind,
                                after: None,
                                detection: source.detection,
                                size: source.size,
                                calibration: None,
                            });
                            self.revision += 1;
                        }
                        Err(error) => {
                            self.select(None);
                            self.notify(error, true);
                        }
                    }
                }
                Reply::Preview {
                    path,
                    version,
                    result,
                } => {
                    self.previewing = None;
                    if self.selected_path() != Some(&path) || self.revision != version {
                        continue;
                    }
                    match result {
                        Ok(result) => {
                            if let Some(loaded) = self.loaded.as_mut() {
                                loaded.after = Some(texture(ctx, "Positive", &result.processed));
                                loaded.calibration = Some(result.calibration);
                            }
                        }
                        Err(error) => self.notify(error, true),
                    }
                }
                Reply::Exported(path, result) => {
                    if let Some(export) = self.export.as_mut() {
                        export.done += 1;
                        export.errors += usize::from(result.is_err());
                    }
                    if let Some(item) = self.items.iter_mut().find(|item| item.item.path == path) {
                        item.outcome = Some(result);
                    }
                }
                Reply::ExportDone { cancelled, folder } => {
                    if let Some(export) = self.export.take() {
                        let summary = if cancelled {
                            "已停止"
                        } else {
                            "导出完成"
                        };
                        self.notify(
                            format!(
                                "{summary} · 成功 {} · 失败 {} · {}",
                                export.done - export.errors,
                                export.errors,
                                folder.display()
                            ),
                            export.errors > 0,
                        );
                    }
                }
            }
        }
    }

    fn begin_export(&mut self) {
        let Some(folder) = rfd::FileDialog::new()
            .set_title("选择导出目录")
            .pick_folder()
        else {
            return;
        };
        let items: Vec<_> = self
            .items
            .iter_mut()
            .map(|item| {
                item.outcome = None;
                item.item.clone()
            })
            .collect();
        let total = items.len();
        let cancel = Arc::new(AtomicBool::new(false));
        let work = Work::Export {
            items,
            folder,
            settings: self.settings.clone(),
            format: self.format,
            cancel: cancel.clone(),
        };
        if self.input.send(work).is_ok() {
            self.export = Some(Export {
                cancel,
                total,
                done: 0,
                errors: 0,
            });
        }
    }

    fn load_settings(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("JSON", &["json"])
            .pick_file()
        else {
            return;
        };
        let result = batch::read_json::<Settings>(&path).and_then(|settings| {
            settings.validate()?;
            Ok(settings)
        });
        match result {
            Ok(settings) => {
                self.settings = settings;
                self.notify("已载入批量参数", false);
            }
            Err(error) => self.notify(format!("{error:#}"), true),
        }
    }

    fn save_settings(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("JSON", &["json"])
            .set_file_name("filmframe-settings.json")
            .save_file()
        else {
            return;
        };
        match batch::write_json(&path, &self.settings) {
            Ok(()) => self.notify(format!("已保存参数 · {}", path.display()), false),
            Err(error) => self.notify(format!("{error:#}"), true),
        }
    }

    fn load_profile(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("JSON", &["json"])
            .pick_file()
        else {
            return;
        };
        let result = batch::read_json::<Profile>(&path).and_then(|profile| {
            profile.validate()?;
            Ok(profile)
        });
        match result {
            Ok(profile) => self.settings.conversion.profile = Some(profile),
            Err(error) => self.notify(format!("{error:#}"), true),
        }
    }

    fn header(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("header")
            .frame(
                egui::Frame::new()
                    .fill(PANEL)
                    .inner_margin(egui::Margin::symmetric(16, 11)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("FilmFrame").size(23.).strong().color(AMBER));
                    ui.label(RichText::new("胶片扫描工作台").color(MUTED));
                    ui.add_space(20.);
                    let ready = self.export.is_none();
                    if ui
                        .add_enabled(ready, egui::Button::new("添加扫描"))
                        .clicked()
                        && let Some(paths) = rfd::FileDialog::new()
                            .add_filter(
                                "支持的扫描文件",
                                &[RAW_EXTENSIONS, RASTER_EXTENSIONS].concat(),
                            )
                            .add_filter("相机 RAW", RAW_EXTENSIONS)
                            .add_filter("TIFF / PNG / JPEG", RASTER_EXTENSIONS)
                            .pick_files()
                    {
                        self.enqueue(&paths);
                    }
                    if ui
                        .add_enabled(ready, egui::Button::new("添加文件夹"))
                        .clicked()
                        && let Some(folder) = rfd::FileDialog::new().pick_folder()
                    {
                        self.enqueue(&[folder]);
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if let Some(export) = &self.export {
                            if ui.button("完成当前张后停止").clicked() {
                                export.cancel.store(true, Ordering::Relaxed);
                            }
                            ui.label(format!("{}/{}", export.done, export.total));
                        } else {
                            let button = egui::Button::new(
                                RichText::new("批量导出")
                                    .color(Color32::from_rgb(32, 24, 19))
                                    .strong(),
                            )
                            .fill(AMBER);
                            if ui
                                .add_enabled(self.gpu.is_some() && !self.items.is_empty(), button)
                                .clicked()
                            {
                                self.begin_export();
                            }
                            combo(
                                ui,
                                "format",
                                &mut self.format,
                                &ExportFormat::ALL,
                                ExportFormat::label,
                            );
                        }
                    });
                });
            });
    }

    fn footer(&self, ctx: &egui::Context) {
        egui::TopBottomPanel::bottom("status")
            .frame(
                egui::Frame::new()
                    .fill(PANEL)
                    .inner_margin(egui::Margin::symmetric(13, 6)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let tint = if self.problem {
                        Color32::LIGHT_RED
                    } else {
                        MUTED
                    };
                    if let Some(export) = &self.export {
                        ui.add(
                            egui::ProgressBar::new(export.done as f32 / export.total as f32)
                                .desired_width(180.)
                                .show_percentage()
                                .fill(AMBER),
                        );
                        ui.label(format!("正在导出 · {} 张失败", export.errors));
                    } else {
                        ui.add(
                            egui::Label::new(RichText::new(&self.status).color(tint).small())
                                .truncate(),
                        )
                        .on_hover_text(&self.status);
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if let Some(gpu) = &self.gpu {
                            ui.label(RichText::new(gpu).small().color(MUTED));
                        }
                    });
                });
            });
    }

    fn queue(&mut self, ctx: &egui::Context) {
        egui::SidePanel::left("queue")
            .exact_width(224.)
            .frame(
                egui::Frame::new()
                    .fill(PANEL)
                    .inner_margin(egui::Margin::symmetric(12, 14)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("扫描队列  {}", self.items.len())).strong());
                    if ui
                        .add_enabled(
                            self.selected.is_some() && self.export.is_none(),
                            egui::Button::new("移除"),
                        )
                        .clicked()
                    {
                        let old = self.selected.take().expect("selected row");
                        self.items.remove(old);
                        self.loaded = None;
                        self.tool = Tool::None;
                        self.revision += 1;
                        if !self.items.is_empty() {
                            self.select(Some(old.min(self.items.len() - 1)));
                        }
                    }
                });
                ui.separator();
                let mut pick = None;
                egui::ScrollArea::vertical()
                    .auto_shrink([false; 2])
                    .show(ui, |ui| {
                        if self.items.is_empty() {
                            ui.label(
                                RichText::new("支持相机 RAW、TIFF、PNG 和 JPEG")
                                    .small()
                                    .color(MUTED),
                            );
                        }
                        for (index, item) in self.items.iter().enumerate() {
                            let name = item
                                .item
                                .path
                                .file_name()
                                .unwrap_or_default()
                                .to_string_lossy();
                            let selected = self.selected == Some(index);
                            let response = ui.add_sized(
                                [ui.available_width(), 29.],
                                egui::Button::new(
                                    RichText::new(name.as_ref()).color(if selected {
                                        AMBER
                                    } else {
                                        TEXT
                                    }),
                                )
                                .truncate()
                                .selected(selected),
                            );
                            if response
                                .on_hover_text(item.item.path.display().to_string())
                                .clicked()
                            {
                                pick = Some(index);
                            }
                            if let Some(result) = &item.outcome {
                                let (message, color, details) = match result {
                                    Ok(done) => (
                                        format!(
                                            "✓  {} × {}",
                                            done.output_size[0], done.output_size[1]
                                        ),
                                        Color32::LIGHT_GREEN,
                                        done.output.display().to_string(),
                                    ),
                                    Err(error) => {
                                        ("导出失败".into(), Color32::LIGHT_RED, error.clone())
                                    }
                                };
                                ui.label(RichText::new(message).small().color(color))
                                    .on_hover_text(details);
                            }
                        }
                    });
                if let Some(index) = pick {
                    self.select(Some(index));
                }
            });
    }

    fn inspector(&mut self, ctx: &egui::Context) {
        egui::SidePanel::right("inspector")
            .exact_width(328.)
            .frame(
                egui::Frame::new()
                    .fill(PANEL)
                    .inner_margin(egui::Margin::symmetric(14, 14)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut self.tab, Tab::Convert, "转换");
                    ui.selectable_value(&mut self.tab, Tab::Adjust, "调色");
                    ui.selectable_value(&mut self.tab, Tab::Crop, "裁切");
                    ui.menu_button("参数", |ui| {
                        if ui.button("保存批量参数").clicked() {
                            ui.close_menu();
                            self.save_settings();
                        }
                        if ui.button("载入批量参数").clicked() {
                            ui.close_menu();
                            self.load_settings();
                        }
                    });
                });
                ui.separator();
                if self.export.is_some() {
                    ui.disable();
                }
                egui::ScrollArea::vertical()
                    .auto_shrink([false; 2])
                    .show(ui, |ui| match self.tab {
                        Tab::Convert => self.conversion(ui),
                        Tab::Adjust => self.adjust(ui),
                        Tab::Crop => self.crop_controls(ui),
                    });
            });
    }

    fn conversion(&mut self, ui: &mut egui::Ui) {
        section(ui, "负片反相");
        ui.label("扫描类型");
        combo(
            ui,
            "film",
            &mut self.settings.conversion.film,
            &FilmType::ALL,
            FilmType::label,
        );
        ui.label("TIFF / PNG / JPEG 编码");
        combo(
            ui,
            "encoding",
            &mut self.settings.conversion.encoding,
            &[Encoding::Srgb, Encoding::Linear],
            |encoding| match encoding {
                Encoding::Srgb => "sRGB",
                Encoding::Linear => "线性 RGB",
            },
        );
        if self
            .loaded
            .as_ref()
            .is_some_and(|loaded| loaded.kind == InputKind::CameraRaw)
        {
            ui.label(RichText::new("相机 RAW · 自动使用线性 RGB").color(AMBER));
        }
        let enabled = self.settings.conversion.film != FilmType::Positive;
        ui.add_enabled_ui(enabled, |ui| {
            ui.label("去色罩算法");
            combo(
                ui,
                "method",
                &mut self.settings.conversion.method,
                &Method::ALL,
                Method::label,
            );
            ui.separator();
            section(ui, "胶片片基");
            if let Some(profile) = &self.settings.conversion.profile {
                ui.label(RichText::new(&profile.name).strong().color(AMBER));
            } else {
                combo(
                    ui,
                    "stock",
                    &mut self.settings.conversion.stock,
                    &Stock::ALL,
                    Stock::label,
                );
            }
            ui.horizontal(|ui| {
                if ui.button("导入胶片预设").clicked() {
                    self.load_profile();
                }
                if self.settings.conversion.profile.is_some() && ui.button("清除预设").clicked()
                {
                    self.settings.conversion.profile = None;
                }
            });
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(
                        self.loaded.is_some(),
                        egui::Button::new("拾取片基").selected(self.tool == Tool::Base),
                    )
                    .clicked()
                {
                    self.tool = if self.tool == Tool::Base {
                        Tool::None
                    } else {
                        Tool::Base
                    };
                    if self.tool == Tool::Base {
                        self.view = View::Before;
                    }
                }
                if let Some(index) = self.selected
                    && self.items[index].item.tweaks.base_pick.is_some()
                    && ui.button("清除取样").clicked()
                {
                    self.items[index].item.tweaks.base_pick = None;
                    self.revision += 1;
                }
            });
        });
        if let Some(calibration) = self.loaded.as_ref().and_then(|loaded| loaded.calibration) {
            ui.separator();
            ui.label(
                RichText::new(format!("当前扫描 · {}", calibration.film.label())).color(AMBER),
            );
            ui.label(
                RichText::new(format!("片基来源 · {}", calibration.base_source.label()))
                    .color(MUTED),
            );
        }
    }

    fn adjust(&mut self, ui: &mut egui::Ui) {
        let post = &mut self.settings.conversion.post;
        ui.horizontal(|ui| {
            section(ui, "后处理");
            if ui.small_button("重置调色").clicked() {
                *post = color::Post::default();
            }
        });
        ui.horizontal(|ui| {
            ui.label("调性");
            combo(ui, "tone-curve", &mut post.curve, &Curve::ALL, Curve::label);
        });
        slider(ui, "曝光", &mut post.exposure, -4. ..=4., false);
        slider(ui, "亮度", &mut post.brightness, -1. ..=1., true);
        slider(ui, "对比度", &mut post.contrast, -1. ..=1., true);
        slider(ui, "高调", &mut post.lights, -1. ..=1., true);
        slider(ui, "暗调", &mut post.darks, -1. ..=1., true);
        slider(ui, "白色", &mut post.whites, -1. ..=1., true);
        slider(ui, "黑色", &mut post.blacks, -1. ..=1., true);
        ui.separator();
        slider(ui, "辉光", &mut post.glow, 0. ..=1., true);
        slider(ui, "褪色", &mut post.fade, 0. ..=1., true);
        slider(ui, "饱和度", &mut post.saturation, -1. ..=1., true);
        slider(ui, "锐化", &mut post.sharpen, 0. ..=1., true);
        ui.horizontal(|ui| {
            ui.checkbox(&mut post.soft_highs, "柔化高光");
            ui.checkbox(&mut post.soft_lows, "柔化暗部");
        });
        slider(ui, "白场剪切", &mut post.white_clip, 0. ..=0.2, true);
        slider(ui, "黑场剪切", &mut post.black_clip, 0. ..=0.2, true);
        ui.separator();
        section(ui, "分区白平衡");
        ui.horizontal(|ui| {
            for (index, label) in ["全局", "中间调", "高光", "阴影"].into_iter().enumerate()
            {
                ui.selectable_value(&mut self.zone, index, label);
            }
        });
        slider(
            ui,
            "色温",
            &mut post.temperature[self.zone],
            -1. ..=1.,
            true,
        );
        slider(ui, "色调", &mut post.tint[self.zone], -1. ..=1., true);
    }

    fn crop_controls(&mut self, ui: &mut egui::Ui) {
        section(ui, "片边与画幅");
        ui.checkbox(&mut self.settings.auto_crop, "自动找片边并拉正");
        slider(ui, "内缩 / 边", &mut self.settings.margin, 0. ..=0.18, true);
        ui.label("输出比例");
        combo(
            ui,
            "aspect",
            &mut self.settings.aspect,
            &Aspect::ALL,
            Aspect::label,
        );
        ui.separator();
        let Some(index) = self.selected else {
            return;
        };
        let Some(loaded) = self.loaded.as_ref() else {
            return;
        };
        let tweaks = &mut self.items[index].item.tweaks;
        let geometry = batch::geometry(loaded.detection, loaded.size, &self.settings, *tweaks);
        if geometry.manual {
            ui.label(RichText::new("已使用手动片边").color(AMBER));
        } else if loaded.detection.found {
            ui.label(
                RichText::new(format!(
                    "片边置信度 {:.0}%",
                    loaded.detection.confidence * 100.
                ))
                .color(AMBER),
            );
        } else {
            ui.label(RichText::new("片边不明确 · 保留完整扫描").color(MUTED));
        }
        ui.label(format!(
            "{}  {:.3}:1",
            geometry.format.label, geometry.format.long_to_short
        ));
        if !geometry.format.estimated {
            ui.label(format!("原始倾角 {:+.2}°", geometry.angle_deg));
        } else {
            ui.label(RichText::new("根据扫描尺寸估计").color(MUTED));
        }
        let crop = batch::crop(geometry, &self.settings, None).rotated(tweaks.rotation);
        ui.label(format!("输出尺寸 {} × {}", crop.width, crop.height));
        ui.horizontal(|ui| {
            if ui
                .add_enabled(
                    self.export.is_none(),
                    egui::Button::new("拖动四角").selected(self.tool == Tool::Crop),
                )
                .clicked()
            {
                self.tool = if self.tool == Tool::Crop {
                    Tool::None
                } else {
                    Tool::Crop
                };
                if self.tool == Tool::Crop {
                    self.view = View::Before;
                }
            }
            if ui
                .add_enabled(tweaks.manual.is_some(), egui::Button::new("恢复自动边界"))
                .clicked()
            {
                tweaks.manual = None;
                self.revision += 1;
            }
        });
    }

    fn preview_controls(&mut self, ui: &mut egui::Ui, index: usize) {
        let ready = self.loaded.is_some();
        let can_rotate = ready && self.export.is_none();
        ui.horizontal_wrapped(|ui| {
            for (label, direction) in [("左转 90°", Rotation::Left), ("右转 90°", Rotation::Right)]
            {
                if ui
                    .add_enabled(can_rotate, egui::Button::new(label))
                    .clicked()
                {
                    let rotation = &mut self.items[index].item.tweaks.rotation;
                    *rotation = rotation.then(direction);
                    self.navigation.rotate(direction);
                    ui.ctx().request_repaint();
                }
            }
            ui.label(
                RichText::new(format!(
                    "{}°",
                    self.items[index].item.tweaks.rotation.degrees()
                ))
                .color(MUTED),
            )
            .on_hover_text("导出时使用的顺时针旋转角度");
            ui.separator();
            if ui
                .add_enabled(ready && self.navigation.zoom > 1., egui::Button::new("−"))
                .on_hover_text("缩小预览")
                .clicked()
            {
                self.navigation.scale(0.8);
            }
            ui.label(RichText::new(format!("{:.0}%", self.navigation.zoom * 100.)).color(MUTED))
                .on_hover_text("滚轮缩放，拖动照片平移");
            if ui
                .add_enabled(
                    ready && self.navigation.zoom < preview::MAX_ZOOM,
                    egui::Button::new("+"),
                )
                .on_hover_text("放大预览")
                .clicked()
            {
                self.navigation.scale(1.25);
            }
            if ui
                .add_enabled(ready, egui::Button::new("适应窗口"))
                .clicked()
            {
                self.navigation = Navigation::default();
            }
        });
    }

    fn viewer(&mut self, ctx: &egui::Context) {
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(CANVAS)
                    .inner_margin(egui::Margin::symmetric(16, 12)),
            )
            .show(ctx, |ui| {
                let Some(index) = self.selected else {
                    ui.centered_and_justified(|ui| {
                        ui.label(
                            RichText::new(if self.items.is_empty() {
                                "将扫描照片拖到这里"
                            } else {
                                "从队列选择一张扫描"
                            })
                            .size(24.)
                            .color(MUTED),
                        );
                    });
                    return;
                };
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut self.view, View::Before, "原始扫描");
                    ui.selectable_value(&mut self.view, View::After, "正片预览");
                    ui.selectable_value(&mut self.view, View::Compare, "并排对照");
                    if self.view == View::After {
                        self.tool = Tool::None;
                    }
                    let hint = match self.tool {
                        Tool::Crop => "拖动片框的任意角点",
                        Tool::Base => "点击一块未曝光、无孔的片基",
                        Tool::None => "",
                    };
                    ui.label(RichText::new(hint).small().color(MUTED));
                });
                self.preview_controls(ui, index);
                ui.separator();
                let Some(loaded) = &self.loaded else {
                    ui.centered_and_justified(|ui| {
                        ui.label("正在读取扫描…");
                    });
                    return;
                };
                let item = &mut self.items[index].item;
                let geometry =
                    batch::geometry(loaded.detection, loaded.size, &self.settings, item.tweaks);
                let area = ui.available_rect_before_wrap().shrink2(Vec2::new(3., 6.));
                let mut before_area = area;
                let mut after_area = area;
                if self.view == View::Compare {
                    before_area.max.x = area.center().x - 7.;
                    after_area.min.x = area.center().x + 7.;
                    ui.painter()
                        .vline(area.center().x, area.y_range(), Stroke::new(1_f32, PANEL));
                }
                let tool = if self.export.is_none() {
                    self.tool
                } else {
                    Tool::None
                };
                let before = (self.view != View::After).then(|| Pane {
                    viewport: before_area,
                    texture: if self.settings.conversion.encoding == Encoding::Linear {
                        loaded.original_linear.as_ref().unwrap_or(&loaded.original)
                    } else {
                        &loaded.original
                    },
                    rotation: item.tweaks.rotation,
                });
                let after = loaded
                    .after
                    .as_ref()
                    .filter(|_| self.view != View::Before)
                    .map(|texture| Pane {
                        viewport: after_area,
                        texture,
                        rotation: item.tweaks.rotation,
                    });
                let before_response = before.as_ref().map(|pane| {
                    let response = pane.interact(
                        ui,
                        "original-pane",
                        tool == Tool::Base,
                        self.navigation.zoom,
                    );
                    pane.navigate(&response, &mut self.navigation);
                    response
                });
                if let Some(pane) = &after {
                    let response = pane.interact(ui, "positive-pane", false, self.navigation.zoom);
                    pane.navigate(&response, &mut self.navigation);
                }
                if let Some((pane, response)) = before.as_ref().zip(before_response.as_ref()) {
                    let placed = pane.paint(ui, &self.navigation);
                    if let Some(change) = edit_original(
                        ui,
                        &placed,
                        response,
                        tool,
                        loaded.detection,
                        geometry,
                        &self.settings,
                        item.tweaks,
                    ) {
                        match change {
                            Change::Quad(quad) => item.tweaks.manual = Some(quad),
                            Change::Base(point) => {
                                item.tweaks.base_pick = Some(point);
                                self.tool = Tool::None;
                                self.view = View::After;
                            }
                        }
                        self.revision += 1;
                    }
                }
                if self.view != View::Before {
                    if let Some(pane) = &after {
                        pane.paint(ui, &self.navigation);
                    } else {
                        ui.painter().text(
                            after_area.center(),
                            egui::Align2::CENTER_CENTER,
                            if self.gpu.is_some() {
                                "正在渲染正片…"
                            } else {
                                "等待 GPU"
                            },
                            FontId::new(16., FontFamily::Proportional),
                            MUTED,
                        );
                    }
                }
            });
    }
}

impl eframe::App for Desk {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.receive(ctx);
        if self.export.is_none() {
            let photos = ctx.input(|state| {
                state
                    .raw
                    .dropped_files
                    .iter()
                    .filter_map(|file| file.path.clone())
                    .collect::<Vec<_>>()
            });
            if !photos.is_empty() {
                self.enqueue(&photos);
            }
        }
        let previous = self.settings.clone();
        self.header(ctx);
        self.footer(ctx);
        self.queue(ctx);
        self.inspector(ctx);
        self.viewer(ctx);
        if self.settings != previous {
            self.revision += 1;
        }
        self.load_selected();
        self.request_preview();
    }
}

fn section(ui: &mut egui::Ui, title: &str) {
    ui.label(RichText::new(title).size(17.).strong());
}

fn combo<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    id: &str,
    selected: &mut T,
    values: &[T],
    label: impl Fn(T) -> &'static str,
) {
    egui::ComboBox::from_id_salt(id)
        .selected_text(label(*selected))
        .show_ui(ui, |ui| {
            for &value in values {
                ui.selectable_value(selected, value, label(value));
            }
        });
}

fn slider(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    percent: bool,
) {
    ui.horizontal(|ui| {
        ui.add_sized([79., 20.], egui::Label::new(label));
        let fine = percent && *range.end() <= 0.2;
        let step = match (percent, fine) {
            (true, true) => 0.0005,
            (true, false) => 0.01,
            _ => 0.05,
        };
        let control = egui::Slider::new(value, range).step_by(step);
        if percent {
            ui.add(
                control
                    .custom_formatter(move |v, _| {
                        let digits = if fine { 2 } else { 0 };
                        format!("{:.digits$}%", v * 100.)
                    })
                    .custom_parser(|s| {
                        s.trim()
                            .trim_end_matches('%')
                            .parse::<f64>()
                            .ok()
                            .map(|v| v / 100.)
                    }),
            );
        } else {
            ui.add(control.suffix(" EV"));
        }
    });
}

fn texture(ctx: &egui::Context, name: &str, image: &RgbImage) -> TextureHandle {
    ctx.load_texture(
        name,
        ColorImage::from_rgb(
            [image.width() as usize, image.height() as usize],
            image.as_raw(),
        ),
        egui::TextureOptions::LINEAR,
    )
}

enum Change {
    Quad(Quad),
    Base(Point),
}

fn edit_original(
    ui: &egui::Ui,
    photo: &PlacedPhoto,
    response: &Response,
    tool: Tool,
    detection: Detection,
    geometry: Geometry,
    settings: &Settings,
    tweaks: Tweaks,
) -> Option<Change> {
    let painter = ui.painter().with_clip_rect(photo.viewport);
    if let Some(point) = tweaks.base_pick {
        painter.circle_stroke(photo.to_screen(point), 7., Stroke::new(1.5_f32, AMBER));
    }
    if tool == Tool::Base {
        if response.clicked()
            && let Some(p) = response.interact_pointer_pos()
            && photo.rect.contains(p)
        {
            return Some(Change::Base(photo.to_source(p)));
        }
        return None;
    }
    let edge = tweaks.manual.unwrap_or(detection.quad);
    if tool != Tool::Crop && !geometry.corrected {
        return None;
    }
    let mask = if tool == Tool::Crop {
        edge
    } else {
        let crop = batch::crop(geometry, settings, None);
        let [u, v, w, h] = crop.region;
        Quad(
            [(u, v), (u + w, v), (u + w, v + h), (u, v + h)]
                .map(|(x, y)| crop.projection.map(x, y)),
        )
    };
    let corners = mask.0.map(|point| photo.to_screen(point));
    painter.add(egui::Shape::closed_line(
        corners.to_vec(),
        Stroke::new(1.5_f32, AMBER),
    ));
    if tool != Tool::Crop {
        return None;
    }
    let mut moved = edge;
    for (index, position) in corners.into_iter().enumerate() {
        let hit = Rect::from_center_size(position, Vec2::splat(25.)).intersect(photo.viewport);
        if !hit.is_positive() {
            continue;
        }
        painter.circle_filled(position, 5., AMBER);
        let response = ui
            .interact(hit, ui.id().with(("corner", index)), Sense::drag())
            .on_hover_cursor(egui::CursorIcon::Grab);
        if response.dragged()
            && let Some(pointer) = response.interact_pointer_pos()
        {
            moved.0[index] = photo.to_source(pointer);
        }
    }
    (moved != edge && moved.valid()).then_some(Change::Quad(moved))
}
