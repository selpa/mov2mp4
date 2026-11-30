use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align, Color32, FontData, FontDefinitions, FontFamily, Frame, Layout, RichText, Stroke,
    Vec2,
};

use crate::{convert_heif, convert_mov, EmbeddedFfmpeg, EmbeddedHeif, Kind};

const BG: Color32 = Color32::from_rgb(246, 245, 242);
const WHITE: Color32 = Color32::WHITE;
const CHARCOAL: Color32 = Color32::from_rgb(43, 43, 40);
const SLATE: Color32 = Color32::from_rgb(62, 61, 57);
const MUTED: Color32 = Color32::from_rgb(109, 107, 102);
const LINE: Color32 = Color32::from_rgb(222, 219, 213);
const HEADER_BG: Color32 = Color32::from_rgb(239, 237, 233);
const SUCCESS: Color32 = Color32::from_rgb(49, 105, 77);
const ERROR: Color32 = Color32::from_rgb(164, 72, 62);

enum Status {
    Pending,
    Running,
    Done(f64),
    Skipped,
    Failed(String),
}

struct Row {
    path: PathBuf,
    status: Status,
}

enum Progress {
    Started(usize),
    Skipped(usize),
    Finished(usize, Result<f64, String>),
}

struct NativeApp {
    rows: Vec<Row>,
    active: Vec<usize>,
    sender: Sender<Progress>,
    receiver: Receiver<Progress>,
    busy: bool,
    notice: String,
}

pub fn run() -> Result<(), String> {
    hide_own_console();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([400.0, 520.0])
            .with_resizable(false)
            .with_maximize_button(false)
            .with_icon(egui::IconData {
                rgba: include_bytes!("../assets/window-icon.rgba").to_vec(),
                width: 64,
                height: 64,
            }),
        ..Default::default()
    };
    eframe::run_native(
        "mov2mp4",
        options,
        Box::new(|cc| Ok(Box::new(NativeApp::new(cc)))),
    )
    .map_err(|error| format!("화면을 열 수 없습니다: {error}"))
}

impl NativeApp {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let mut fonts = FontDefinitions::default();
        if let Ok(bytes) = fs::read(r"C:\Windows\Fonts\malgun.ttf") {
            fonts
                .font_data
                .insert("malgun".into(), FontData::from_owned(bytes).into());
            if let Some(family) = fonts.families.get_mut(&FontFamily::Proportional) {
                family.insert(0, "malgun".into());
            }
        }
        if let Ok(bytes) = fs::read(r"C:\Windows\Fonts\seguiemj.ttf") {
            fonts
                .font_data
                .insert("segoe emoji".into(), FontData::from_owned(bytes).into());
            if let Some(family) = fonts.families.get_mut(&FontFamily::Proportional) {
                family.push("segoe emoji".into());
            }
        }
        cc.egui_ctx.set_fonts(fonts);
        cc.egui_ctx.set_theme(egui::Theme::Light);
        let mut style = (*cc.egui_ctx.style_of(egui::Theme::Light)).clone();
        style.visuals = egui::Visuals::light();
        style.visuals.panel_fill = BG;
        style.visuals.override_text_color = Some(CHARCOAL);
        style.visuals.widgets.active.bg_fill = SLATE;
        style.visuals.widgets.inactive.bg_fill = Color32::from_rgb(237, 235, 231);
        style.visuals.widgets.hovered.bg_fill = Color32::from_rgb(227, 224, 219);
        for widget in [
            &mut style.visuals.widgets.noninteractive,
            &mut style.visuals.widgets.inactive,
            &mut style.visuals.widgets.hovered,
            &mut style.visuals.widgets.active,
            &mut style.visuals.widgets.open,
        ] {
            widget.corner_radius = egui::CornerRadius::same(3);
        }
        style.spacing.item_spacing = Vec2::new(8.0, 5.0);
        cc.egui_ctx.set_style_of(egui::Theme::Light, style);
        let (sender, receiver) = mpsc::channel();
        Self {
            rows: Vec::new(),
            active: Vec::new(),
            sender,
            receiver,
            busy: false,
            notice: String::new(),
        }
    }

    fn add_paths(&mut self, paths: Vec<PathBuf>) {
        let mut files = Vec::new();
        for path in paths {
            if path.is_dir() {
                match fs::read_dir(&path) {
                    Ok(entries) => files.extend(
                        entries
                            .filter_map(Result::ok)
                            .map(|e| e.path())
                            .filter(|p| p.is_file() && supported(p)),
                    ),
                    Err(error) => self.notice = format!("폴더를 읽을 수 없습니다: {error}"),
                }
            } else if path.is_file() && supported(&path) {
                files.push(path);
            }
        }
        files.sort();
        files.dedup();
        let before = self.rows.len();
        for path in files {
            if !self.rows.iter().any(|row| row.path == path) {
                self.rows.push(Row {
                    path,
                    status: Status::Pending,
                });
            }
        }
        if self.rows.len() > before {
            self.notice.clear();
        } else if self.notice.is_empty() {
            self.notice = "새로 추가할 MOV, HEIC, HEIF 파일이 없습니다.".into();
        }
    }

    fn start_all(&mut self) {
        self.start_indices((0..self.rows.len()).collect());
    }

    fn start_one(&mut self, index: usize) {
        self.start_indices(vec![index]);
    }

    fn start_indices(&mut self, indices: Vec<usize>) {
        if self.busy || indices.is_empty() {
            return;
        }
        self.busy = true;
        self.notice = "변환하고 있습니다.".into();
        self.active = indices;
        let mut paths = Vec::with_capacity(self.active.len());
        for &index in &self.active {
            if let Some(row) = self.rows.get_mut(index) {
                row.status = Status::Pending;
                paths.push((index, row.path.clone()));
            }
        }
        let sender = self.sender.clone();
        thread::spawn(move || convert_all(paths, sender));
    }

    fn receive_progress(&mut self) {
        while let Ok(progress) = self.receiver.try_recv() {
            match progress {
                Progress::Started(index) => {
                    if let Some(row) = self.rows.get_mut(index) {
                        row.status = Status::Running;
                    }
                }
                Progress::Skipped(index) => {
                    if let Some(row) = self.rows.get_mut(index) {
                        row.status = Status::Skipped;
                    }
                }
                Progress::Finished(index, result) => {
                    if let Some(row) = self.rows.get_mut(index) {
                        row.status = match result {
                            Ok(seconds) => Status::Done(seconds),
                            Err(error) => Status::Failed(error),
                        };
                    }
                }
            }
            if self.busy
                && self.active.iter().all(|&index| {
                    self.rows.get(index).is_some_and(|row| {
                        matches!(
                            row.status,
                            Status::Done(_) | Status::Skipped | Status::Failed(_)
                        )
                    })
                })
            {
                self.busy = false;
                let converted = self
                    .active
                    .iter()
                    .filter(|&&index| matches!(self.rows[index].status, Status::Done(_)))
                    .count();
                let skipped = self
                    .active
                    .iter()
                    .filter(|&&index| matches!(self.rows[index].status, Status::Skipped))
                    .count();
                let failed = self
                    .active
                    .iter()
                    .filter(|&&index| matches!(self.rows[index].status, Status::Failed(_)))
                    .count();
                self.notice = if failed > 0 {
                    format!("변환 {converted}개 · 건너뜀 {skipped}개 · 실패 {failed}개")
                } else if skipped > 0 {
                    format!("변환 {converted}개 · 건너뜀 {skipped}개")
                } else {
                    "모든 파일의 변환이 완료되었습니다.".into()
                };
                self.active.clear();
            }
        }
    }

    fn main_panel(&mut self, root: &mut egui::Ui) {
        egui::CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(BG)
                    .inner_margin(egui::Margin::symmetric(16, 12)),
            )
            .show(root, |ui| {
                ui.label(RichText::new("파일 변환").size(18.0).strong());
                ui.label(
                    RichText::new("MOV → MP4  ·  HEIC / HEIF → JPG")
                        .size(12.0)
                        .color(MUTED),
                );
                ui.add_space(10.0);
                self.selectors(ui);
                ui.add_space(12.0);
                self.queue(ui);
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    let button = egui::Button::new(
                        RichText::new(if self.busy {
                            "변환 중…"
                        } else {
                            "전체 변환"
                        })
                        .size(13.0)
                        .strong()
                        .color(WHITE),
                    )
                    .fill(SLATE)
                    .corner_radius(3.0)
                    .min_size(Vec2::new(120.0, 34.0));
                    if ui
                        .add_enabled(!self.busy && !self.rows.is_empty(), button)
                        .clicked()
                    {
                        self.start_all();
                    }
                    let text = if self.notice.is_empty() {
                        "결과 파일은 원본 폴더에 저장됩니다."
                    } else {
                        &self.notice
                    };
                    ui.add(
                        egui::Label::new(RichText::new(text).size(11.0).color(MUTED)).truncate(),
                    )
                    .on_hover_text(text);
                });
            });
    }

    fn selectors(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            if ui
                .add_enabled(
                    !self.busy,
                    egui::Button::new(
                        RichText::new("📄  파일 선택")
                            .size(12.0)
                            .strong()
                            .color(WHITE),
                    )
                    .fill(SLATE)
                    .min_size(Vec2::new(84.0, 28.0)),
                )
                .clicked()
            {
                if let Some(paths) = rfd::FileDialog::new()
                    .add_filter("변환 가능한 파일", &["mov", "heic", "heif"])
                    .pick_files()
                {
                    self.add_paths(paths);
                }
            }
            if ui
                .add_enabled(
                    !self.busy,
                    egui::Button::new(RichText::new("📁  폴더 선택").size(12.0))
                        .min_size(Vec2::new(84.0, 28.0)),
                )
                .clicked()
            {
                if let Some(path) = rfd::FileDialog::new().pick_folder() {
                    self.add_paths(vec![path]);
                }
            }
        });
    }

    fn queue(&mut self, ui: &mut egui::Ui) {
        let width = ui.available_width();
        Frame::new()
            .fill(WHITE)
            .stroke(Stroke::new(1.0, LINE))
            .corner_radius(3.0)
            .inner_margin(egui::Margin::symmetric(12, 6))
            .show(ui, |ui| {
                ui.set_min_width(width - 24.0);
                let header_width = ui.available_width();
                Frame::new()
                    .fill(HEADER_BG)
                    .corner_radius(2.0)
                    .inner_margin(egui::Margin::symmetric(8, 4))
                    .show(ui, |ui| {
                        ui.set_min_width(header_width - 16.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("파일 목록").size(13.0).strong().color(SLATE));
                            ui.label(
                                RichText::new(format!("{}개", self.rows.len()))
                                    .size(12.0)
                                    .color(MUTED),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui
                                    .add_enabled(
                                        !self.busy && !self.rows.is_empty(),
                                        egui::Button::new(
                                            RichText::new("목록 제외").size(11.0).color(SLATE),
                                        )
                                        .fill(WHITE)
                                        .stroke(Stroke::new(1.0, LINE))
                                        .min_size(Vec2::new(66.0, 22.0)),
                                    )
                                    .clicked()
                                {
                                    self.rows.clear();
                                    self.notice.clear();
                                }
                            });
                        });
                    });
                ui.add_space(2.0);
                ui.spacing_mut().scroll.floating = false;
                egui::ScrollArea::vertical()
                    .max_height(280.0)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        ui.set_min_height(280.0);
                        if self.rows.is_empty() {
                            ui.add_space(100.0);
                            ui.vertical_centered(|ui| {
                                ui.label(
                                    RichText::new("선택한 파일이 없습니다")
                                        .size(13.0)
                                        .color(CHARCOAL),
                                );
                                ui.label(
                                    RichText::new("MOV, HEIC, HEIF 파일을 추가해 주세요.")
                                        .size(11.0)
                                        .color(MUTED),
                                );
                            });
                        } else {
                            let mut remove = None;
                            let mut run = None;
                            for (index, row) in self.rows.iter().enumerate() {
                                if index > 0 {
                                    ui.separator();
                                }
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 5.0;
                                    let kind = if Kind::Mov.matches(&row.path) {
                                        Kind::Mov
                                    } else {
                                        Kind::Heif
                                    };
                                    file_icon(ui, kind);
                                    ui.allocate_ui_with_layout(
                                        Vec2::new((ui.available_width() - 145.0).max(105.0), 22.0),
                                        Layout::left_to_right(Align::Center),
                                        |ui| {
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(
                                                        row.path
                                                            .file_name()
                                                            .unwrap_or_default()
                                                            .to_string_lossy(),
                                                    )
                                                    .size(12.0),
                                                )
                                                .truncate(),
                                            )
                                            .on_hover_text(row.path.display().to_string());
                                        },
                                    );
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if ui
                                            .add_enabled(
                                                !self.busy,
                                                egui::Button::new(
                                                    RichText::new("×").size(13.0).color(MUTED),
                                                )
                                                .frame(false),
                                            )
                                            .on_hover_text("목록에서 제거")
                                            .clicked()
                                        {
                                            remove = Some(index);
                                        }
                                        if ui
                                            .add_enabled(
                                                !self.busy,
                                                egui::Button::new(
                                                    RichText::new("변환").size(11.0).color(SLATE),
                                                )
                                                .fill(HEADER_BG)
                                                .min_size(Vec2::new(38.0, 22.0)),
                                            )
                                            .clicked()
                                        {
                                            run = Some(index);
                                        }
                                        let (status, color) = match &row.status {
                                            Status::Pending => ("대기".to_owned(), MUTED),
                                            Status::Running => ("변환 중".to_owned(), SLATE),
                                            Status::Done(seconds) => {
                                                (format!("완료 {seconds:.1}초"), SUCCESS)
                                            }
                                            Status::Skipped => ("건너뜀".to_owned(), MUTED),
                                            Status::Failed(_) => ("실패".to_owned(), ERROR),
                                        };
                                        ui.label(RichText::new(status).size(11.0).color(color));
                                    });
                                });
                                if let Status::Failed(error) = &row.status {
                                    ui.horizontal(|ui| {
                                        ui.add_space(22.0);
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(failure_detail(error))
                                                    .size(11.0)
                                                    .color(ERROR),
                                            )
                                            .truncate(),
                                        )
                                        .on_hover_text(error);
                                    });
                                }
                            }
                            if let Some(index) = remove {
                                self.rows.remove(index);
                            } else if let Some(index) = run {
                                self.start_one(index);
                            }
                        }
                    });
            });
    }
}

impl eframe::App for NativeApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.receive_progress();
        if !self.busy {
            let dropped: Vec<_> = ui.input(|input| {
                input
                    .raw
                    .dropped_files
                    .iter()
                    .map(|file| file.path().to_path_buf())
                    .collect()
            });
            if !dropped.is_empty() {
                self.add_paths(dropped);
            }
        }
        self.main_panel(ui);
        if self.busy {
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        }
    }
}

fn supported(path: &Path) -> bool {
    Kind::Mov.matches(path) || Kind::Heif.matches(path)
}

fn file_icon(ui: &mut egui::Ui, kind: Kind) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(18.0), egui::Sense::hover());
    let frame = egui::Rect::from_min_max(
        rect.min + egui::vec2(1.0, 2.0),
        rect.max - egui::vec2(1.0, 2.0),
    );
    let (ink, fill) = match kind {
        Kind::Mov => (
            Color32::from_rgb(167, 98, 70),
            Color32::from_rgb(249, 241, 236),
        ),
        Kind::Heif => (
            Color32::from_rgb(57, 123, 137),
            Color32::from_rgb(237, 246, 247),
        ),
    };
    let painter = ui.painter();
    painter.rect_filled(frame, 2.0, fill);
    painter.rect_stroke(frame, 2.0, Stroke::new(1.1, ink), egui::StrokeKind::Inside);
    match kind {
        Kind::Mov => {
            let center = frame.center();
            painter.add(egui::Shape::convex_polygon(
                vec![
                    center + egui::vec2(-2.0, -3.0),
                    center + egui::vec2(3.0, 0.0),
                    center + egui::vec2(-2.0, 3.0),
                ],
                ink,
                Stroke::NONE,
            ));
        }
        Kind::Heif => {
            painter.circle_filled(frame.min + egui::vec2(11.5, 4.0), 1.4, ink);
            painter.line_segment(
                [
                    frame.min + egui::vec2(2.0, 10.5),
                    frame.min + egui::vec2(6.0, 6.5),
                ],
                Stroke::new(1.1, ink),
            );
            painter.line_segment(
                [
                    frame.min + egui::vec2(6.0, 6.5),
                    frame.min + egui::vec2(11.5, 12.0),
                ],
                Stroke::new(1.1, ink),
            );
        }
    }
}

fn failure_detail(error: &str) -> &str {
    let detail = error.split_once(": ").map_or(error, |(_, detail)| detail);
    let first_line = detail.lines().next().unwrap_or(error).trim();
    if first_line.is_empty() {
        error
    } else {
        first_line
    }
}

fn convert_all(paths: Vec<(usize, PathBuf)>, sender: Sender<Progress>) {
    let mut ffmpeg: Option<Result<EmbeddedFfmpeg, String>> = None;
    let mut heif: Option<Result<EmbeddedHeif, String>> = None;
    for (index, path) in &paths {
        let kind = if Kind::Mov.matches(path) {
            Kind::Mov
        } else {
            Kind::Heif
        };
        if path.with_extension(kind.output_extension()).is_file() {
            let _ = sender.send(Progress::Skipped(*index));
            continue;
        }
        let _ = sender.send(Progress::Started(*index));
        let started = Instant::now();
        let result = if matches!(kind, Kind::Mov) {
            match ffmpeg.get_or_insert_with(EmbeddedFfmpeg::new) {
                Ok(tool) => convert_mov(path, tool.path()),
                Err(error) => Err(error.clone()),
            }
        } else {
            match heif.get_or_insert_with(EmbeddedHeif::new) {
                Ok(tool) => convert_heif(path, tool.path()),
                Err(error) => Err(error.clone()),
            }
        };
        let _ = sender.send(Progress::Finished(
            *index,
            result.map(|_| started.elapsed().as_secs_f64()),
        ));
    }
}

#[cfg(windows)]
fn hide_own_console() {
    unsafe {
        #[link(name = "kernel32")]
        extern "system" {
            fn GetConsoleWindow() -> isize;
            fn GetConsoleProcessList(processes: *mut u32, count: u32) -> u32;
        }
        #[link(name = "user32")]
        extern "system" {
            fn ShowWindow(window: isize, command: i32) -> i32;
        }
        let window = GetConsoleWindow();
        let mut processes = [0u32; 2];
        if window != 0 && GetConsoleProcessList(processes.as_mut_ptr(), 2) == 1 {
            ShowWindow(window, 0);
        }
    }
}
