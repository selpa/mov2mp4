use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align, Color32, FontData, FontDefinitions, FontFamily, Frame, Layout, RichText, Stroke,
    Vec2,
};

use crate::{
    convert_heif_with_location, convert_mov_with_location,
    gps::{self, Location},
    EmbeddedFfmpeg, EmbeddedHeif, Kind,
};
use walkers::{lon_lat, sources::OpenStreetMap, HttpOptions, HttpTiles, Map, MapMemory};

const BG: Color32 = Color32::from_rgb(247, 248, 248);
const WHITE: Color32 = Color32::from_rgb(255, 255, 255);
const CHARCOAL: Color32 = Color32::from_rgb(39, 48, 53);
const SLATE: Color32 = Color32::from_rgb(67, 81, 89);
const PRIMARY_BUTTON: Color32 = Color32::from_rgb(66, 119, 147);
const PRIMARY_PRESSED: Color32 = Color32::from_rgb(49, 96, 121);
const LOCATION_PIN: Color32 = Color32::from_rgb(208, 87, 69);
const MAP_BUTTON: Color32 = Color32::from_rgb(249, 251, 252);
const MAP_BUTTON_BORDER: Color32 = Color32::from_rgb(179, 194, 202);
const MUTED: Color32 = Color32::from_rgb(105, 117, 124);
const LINE: Color32 = Color32::from_rgb(215, 224, 228);
const HEADER_BG: Color32 = Color32::from_rgb(237, 242, 244);
const SUCCESS: Color32 = Color32::from_rgb(53, 112, 79);
const ERROR: Color32 = Color32::from_rgb(174, 72, 66);

const BASE_WIDTH: f32 = 540.0;
const BASE_HEIGHT: f32 = 700.0;
const MAP_WIDTH: f32 = 1140.0;
const MAP_HEIGHT: f32 = 760.0;
const MAP_TILE_HEIGHT: f32 = 475.0;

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
    gps: Result<Option<Location>, String>,
    selected_location: Option<Location>,
    selected_for_location: bool,
}

#[derive(Clone, Copy)]
enum MapTarget {
    Row(usize),
    SelectedImages,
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
    map_target: Option<MapTarget>,
    map_selection: Option<Location>,
    map_tiles: HttpTiles,
    map_memory: MapMemory,
    pin_texture: egui::TextureHandle,
    queue_card_rect: egui::Rect,
}

pub fn run() -> Result<(), String> {
    hide_own_console();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([BASE_WIDTH, BASE_HEIGHT])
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
        style.visuals.widgets.active.bg_fill = PRIMARY_PRESSED;
        style.visuals.widgets.inactive.bg_fill = MAP_BUTTON;
        style.visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, MAP_BUTTON_BORDER);
        style.visuals.widgets.hovered.bg_fill = HEADER_BG;
        style.visuals.selection.bg_fill = PRIMARY_BUTTON;
        style.visuals.selection.stroke = Stroke::new(1.0, WHITE);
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
        let cache = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir)
            .join("mov2mp4")
            .join("map-cache");
        let map_tiles = HttpTiles::with_options(
            OpenStreetMap,
            HttpOptions {
                cache: Some(cache),
                ..Default::default()
            },
            cc.egui_ctx.clone(),
        );
        let pin_image = egui_extras::image::load_svg_bytes_with_size(
            include_bytes!("../assets/location-pin.svg"),
            egui::SizeHint::Width(96),
            &Default::default(),
        )
        .expect("bundled location pin SVG must be valid");
        let pin_texture =
            cc.egui_ctx
                .load_texture("location-pin", pin_image, egui::TextureOptions::LINEAR);
        Self {
            rows: Vec::new(),
            active: Vec::new(),
            sender,
            receiver,
            busy: false,
            notice: String::new(),
            map_target: None,
            map_selection: None,
            map_tiles,
            map_memory: MapMemory::default(),
            pin_texture,
            queue_card_rect: egui::Rect::NOTHING,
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
                    gps: gps::read(&path),
                    path,
                    status: Status::Pending,
                    selected_location: None,
                    selected_for_location: false,
                });
            }
        }
        if self.rows.len() > before {
            self.notice.clear();
        } else if self.notice.is_empty() {
            self.notice = "새로 추가할 영상 또는 이미지 파일이 없습니다.".into();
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
        self.notice = "파일을 처리하고 있습니다.".into();
        self.active = indices;
        let mut paths = Vec::with_capacity(self.active.len());
        for &index in &self.active {
            if let Some(row) = self.rows.get_mut(index) {
                row.status = Status::Pending;
                paths.push((index, row.path.clone(), row.selected_location));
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
                            Ok(seconds) => {
                                if editable_image(&row.path) {
                                    if let Some(location) = row.selected_location.take() {
                                        row.gps = Ok(Some(location));
                                    }
                                }
                                Status::Done(seconds)
                            }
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
                    .filter(|&&index| {
                        matches!(self.rows[index].status, Status::Done(_))
                            && !editable_image(&self.rows[index].path)
                    })
                    .count();
                let saved = self
                    .active
                    .iter()
                    .filter(|&&index| {
                        matches!(self.rows[index].status, Status::Done(_))
                            && editable_image(&self.rows[index].path)
                    })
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
                self.notice = format!("변환 {converted}개 · 위치 저장 {saved}개 · 건너뜀 {skipped}개 · 실패 {failed}개");
                self.active.clear();
            }
        }
    }

    fn main_panel(&mut self, root: &mut egui::Ui) {
        if self.map_target.is_some() {
            egui::Panel::left("files_with_map")
                .exact_size(BASE_WIDTH)
                .resizable(false)
                .frame(
                    Frame::new()
                        .fill(BG)
                        .inner_margin(egui::Margin::symmetric(16, 12)),
                )
                .show(root, |ui| self.main_contents(ui));
            self.map_panel(root);
            return;
        }
        egui::CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(BG)
                    .inner_margin(egui::Margin::symmetric(16, 12)),
            )
            .show(root, |ui| self.main_contents(ui));
    }

    fn main_contents(&mut self, ui: &mut egui::Ui) {
        ui.label(RichText::new("파일 변환").size(18.0).strong());
        ui.label(
            RichText::new("MOV → MP4  ·  HEIC / HEIF → JPG  ·  이미지 GPS")
                .size(12.0)
                .color(MUTED),
        );
        ui.add_space(10.0);
        self.selectors(ui);
        ui.add_space(12.0);
        self.queue(ui);
        ui.add_space(10.0);
        self.queue_actions(ui);
    }

    fn queue_actions(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let button = egui::Button::new(
                RichText::new(if self.busy {
                    "변환 중…"
                } else {
                    "전체 변환·저장"
                })
                .size(13.0)
                .strong()
                .color(WHITE),
            )
            .fill(PRIMARY_BUTTON)
            .stroke(Stroke::new(1.0, MAP_BUTTON_BORDER))
            .corner_radius(3.0)
            .min_size(Vec2::new(132.0, 34.0));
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
            ui.add(egui::Label::new(RichText::new(text).size(12.0).color(MUTED)).truncate())
                .on_hover_text(text);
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
                    .fill(PRIMARY_BUTTON)
                    .stroke(Stroke::new(1.0, MAP_BUTTON_BORDER))
                    .min_size(Vec2::new(90.0, 28.0)),
                )
                .clicked()
            {
                if let Some(paths) = rfd::FileDialog::new()
                    .add_filter(
                        "영상 및 이미지",
                        &["mov", "heic", "heif", "jpg", "jpeg", "png"],
                    )
                    .pick_files()
                {
                    self.add_paths(paths);
                }
            }
            if ui
                .add_enabled(
                    !self.busy,
                    egui::Button::new(RichText::new("📁  폴더 선택").size(12.0))
                        .fill(MAP_BUTTON)
                        .stroke(Stroke::new(1.0, MAP_BUTTON_BORDER))
                        .min_size(Vec2::new(90.0, 28.0)),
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
        let list_height = if self.map_target.is_some() {
            490.0
        } else {
            460.0
        };
        let card = Frame::new()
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
                                            RichText::new("목록 제외").size(12.0).color(SLATE),
                                        )
                                        .fill(WHITE)
                                        .stroke(Stroke::new(1.0, MAP_BUTTON_BORDER))
                                        .min_size(Vec2::new(66.0, 22.0)),
                                    )
                                    .clicked()
                                {
                                    self.rows.clear();
                                    self.map_target = None;
                                    self.notice.clear();
                                }
                                let selected_count = self.rows.iter().filter(|row| row.selected_for_location && bulk_eligible(row)).count();
                                if ui
                                    .add_enabled(
                                        !self.busy && selected_count >= 2,
                                        egui::Button::new(
                                            RichText::new(format!("같은 위치 ({selected_count})"))
                                                .size(12.0)
                                                .color(SLATE),
                                        )
                                        .fill(WHITE)
                                        .stroke(Stroke::new(1.0, MAP_BUTTON_BORDER))
                                        .min_size(Vec2::new(88.0, 22.0)),
                                    )
                                    .on_hover_text("GPS가 없는 이미지 여러 개를 체크한 뒤 같은 위치를 지정합니다.")
                                    .clicked()
                                {
                                    self.open_selected_map();
                                }
                            });
                        });
                    });
                ui.add_space(2.0);
                ui.spacing_mut().scroll.floating = false;
                egui::ScrollArea::vertical()
                    .max_height(list_height)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        ui.set_min_height(list_height);
                        if self.rows.is_empty() {
                            ui.add_space(100.0);
                            ui.vertical_centered(|ui| {
                                ui.label(
                                            RichText::new("선택한 파일이 없습니다")
                                        .size(13.0)
                                        .color(CHARCOAL),
                                );
                                ui.label(
                                    RichText::new("MOV 또는 이미지 파일을 추가해 주세요.")
                                        .size(12.0)
                                        .color(MUTED),
                                );
                            });
                        } else {
                            let mut remove = None;
                            let mut run = None;
                            let mut pick = None;
                            for (index, row) in self.rows.iter_mut().enumerate() {
                                if index > 0 {
                                    ui.separator();
                                }
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 4.0;
                                    let is_video = Kind::Mov.matches(&row.path);
                                    let is_image_only = editable_image(&row.path);
                                    if is_video {
                                        ui.add_space(18.0);
                                    } else {
                                        if bulk_eligible(row) {
                                            ui.add_enabled(
                                                !self.busy,
                                                egui::Checkbox::without_text(&mut row.selected_for_location),
                                            )
                                            .on_hover_text("같은 GPS 위치를 지정할 이미지 선택");
                                        } else {
                                            ui.add_space(18.0);
                                        }
                                    }
                                    file_icon(ui, is_video);
                                    let location = row.selected_location.or_else(|| {
                                        row.gps.as_ref().ok().and_then(|location| *location)
                                    });
                                    if location_pin(ui, &self.pin_texture, location.is_some())
                                        .clicked()
                                        && !self.busy
                                    {
                                        pick = Some(index);
                                    }
                                    ui.allocate_ui_with_layout(
                                        Vec2::new(180.0, 24.0),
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
                                                    .size(13.0),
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
                                                !self.busy
                                                    && (!is_image_only
                                                        || row.selected_location.is_some()),
                                                egui::Button::new(
                                                    RichText::new(if is_image_only {
                                                        "저장"
                                                    } else {
                                                        "변환"
                                                    })
                                                    .size(12.0)
                                                    .color(SLATE),
                                                )
                                                .fill(MAP_BUTTON)
                                                .stroke(Stroke::new(1.0, MAP_BUTTON_BORDER))
                                                .min_size(Vec2::new(40.0, 24.0)),
                                            )
                                            .clicked()
                                        {
                                            run = Some(index);
                                        }
                                        if ui
                                            .add_enabled(
                                                !self.busy,
                                                egui::Button::new(
                                                    RichText::new("GPS")
                                                        .size(12.0)
                                                        .color(CHARCOAL),
                                                )
                                                .fill(MAP_BUTTON)
                                                .stroke(Stroke::new(1.0, MAP_BUTTON_BORDER))
                                                .min_size(Vec2::new(38.0, 24.0)),
                                            )
                                            .on_hover_text(if location.is_some() {
                                                "위치 보기"
                                            } else {
                                                "위치 지정"
                                            })
                                            .clicked()
                                        {
                                            pick = Some(index);
                                        }
                                        let (status, color) = match &row.status {
                                            Status::Pending => ("대기".to_owned(), MUTED),
                                            Status::Running => (
                                                if is_image_only {
                                                    "저장 중"
                                                } else {
                                                    "변환 중"
                                                }
                                                .to_owned(),
                                                SLATE,
                                            ),
                                            Status::Done(seconds) => {
                                                (format!("완료 {seconds:.1}초"), SUCCESS)
                                            }
                                            Status::Skipped => ("건너뜀".to_owned(), MUTED),
                                            Status::Failed(_) => ("실패".to_owned(), ERROR),
                                        };
                                        ui.label(RichText::new(status).size(12.0).color(color));
                                    });
                                });
                                if let Status::Failed(error) = &row.status {
                                    ui.horizontal(|ui| {
                                        ui.add_space(22.0);
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(failure_detail(error))
                                                    .size(12.0)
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
                                if let Some(MapTarget::Row(selected)) = self.map_target {
                                    self.map_target = if selected == index {
                                        None
                                    } else if selected > index {
                                        Some(MapTarget::Row(selected - 1))
                                    } else {
                                        Some(MapTarget::Row(selected))
                                    };
                                }
                            } else if let Some(index) = run {
                                self.start_one(index);
                            } else if let Some(index) = pick {
                                self.open_map(index);
                            }
                        }
                    });
            });
        self.queue_card_rect = card.response.rect;
    }

    fn open_map(&mut self, index: usize) {
        if let Some(row) = self.rows.get(index) {
            let location = row
                .selected_location
                .or_else(|| row.gps.as_ref().ok().and_then(|location| *location));
            self.map_selection = location;
            self.map_memory = MapMemory::default();
            let _ = self
                .map_memory
                .set_zoom(if location.is_some() { 13.0 } else { 5.0 });
            if let Some(location) = location {
                self.map_memory
                    .center_at(lon_lat(location.longitude, location.latitude));
            }
            self.map_target = Some(MapTarget::Row(index));
        }
    }

    fn open_selected_map(&mut self) {
        let mut locations = self
            .rows
            .iter()
            .filter(|row| row.selected_for_location && bulk_eligible(row))
            .map(|row| row.selected_location);
        let first = locations.next().flatten();
        self.map_selection = if locations.all(|location| location == first) {
            first
        } else {
            None
        };
        self.map_memory = MapMemory::default();
        let _ = self.map_memory.set_zoom(if self.map_selection.is_some() {
            13.0
        } else {
            5.0
        });
        if let Some(location) = self.map_selection {
            self.map_memory
                .center_at(lon_lat(location.longitude, location.latitude));
        }
        self.map_target = Some(MapTarget::SelectedImages);
    }

    fn map_panel(&mut self, root: &mut egui::Ui) {
        let Some(target) = self.map_target else {
            return;
        };
        let (filename, read_only) = match target {
            MapTarget::Row(index) => {
                let Some(row) = self.rows.get(index) else {
                    self.map_target = None;
                    return;
                };
                let read_only = row
                    .gps
                    .as_ref()
                    .ok()
                    .and_then(|location| *location)
                    .is_some()
                    || (matches!(row.status, Status::Done(_)) && row.selected_location.is_some());
                (
                    row.path
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned(),
                    read_only,
                )
            }
            MapTarget::SelectedImages => {
                let count = self
                    .rows
                    .iter()
                    .filter(|row| row.selected_for_location && bulk_eligible(row))
                    .count();
                (format!("선택한 이미지 {count}개"), false)
            }
        };
        egui::CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(BG)
                    .inner_margin(egui::Margin::symmetric(14, 12)),
            )
            .show(root, |ui| {
                ui.label(RichText::new("위치 정보").size(16.0).strong());
                ui.label(RichText::new(filename).size(13.0).color(MUTED));
                ui.add_space(6.0);
                ui.label(
                    RichText::new(if read_only {
                        "저장된 위치입니다. 지도를 이동하거나 확대해도 GPS는 바뀌지 않습니다."
                    } else {
                        "지도를 클릭해 위치를 선택하세요. 드래그로 이동할 수 있습니다."
                    })
                    .size(12.0),
                );
                if self.queue_card_rect.is_finite() {
                    ui.add_space(self.queue_card_rect.top() - ui.cursor().top());
                }
                Frame::new()
                    .fill(WHITE)
                    .stroke(Stroke::new(1.0, LINE))
                    .corner_radius(3.0)
                    .inner_margin(egui::Margin::symmetric(12, 6))
                    .show(ui, |ui| {
                        if self.queue_card_rect.is_finite() {
                            ui.set_min_height((self.queue_card_rect.height() - 14.0).max(0.0));
                        }
                        let header_width = ui.available_width();
                        Frame::new()
                            .fill(HEADER_BG)
                            .corner_radius(2.0)
                            .inner_margin(egui::Margin::symmetric(8, 4))
                            .show(ui, |ui| {
                                ui.set_min_width(header_width - 16.0);
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new("지도 보기").size(13.0).strong().color(SLATE),
                                    );
                                    let coordinates = self.map_selection.map_or_else(
                                        || "위치 선택 전".to_owned(),
                                        |location| {
                                            format!(
                                                "위도 {:.5} · 경도 {:.5}",
                                                location.latitude, location.longitude
                                            )
                                        },
                                    );
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        ui.label(
                                            RichText::new(coordinates).size(12.0).color(MUTED),
                                        );
                                    });
                                });
                            });
                        ui.add_space(2.0);
                        ui.allocate_ui(Vec2::new(ui.available_width(), MAP_TILE_HEIGHT), |ui| {
                            Map::new(
                                Some(&mut self.map_tiles),
                                &mut self.map_memory,
                                lon_lat(126.9780, 37.5665),
                            )
                            .zoom_with_ctrl(false)
                            .show(
                                ui,
                                |map_ui, response, projector, _memory| {
                                    if !read_only && response.clicked() {
                                        if let Some(pointer) = response.interact_pointer_pos() {
                                            let point = projector.unproject(pointer.to_vec2());
                                            let location = Location {
                                                latitude: point.y(),
                                                longitude: point.x(),
                                            };
                                            if location.valid() {
                                                self.map_selection = Some(location);
                                            }
                                        }
                                    }
                                    if let Some(location) = self.map_selection {
                                        let position = projector.project(lon_lat(
                                            location.longitude,
                                            location.latitude,
                                        ));
                                        let marker = map_ui.painter().with_clip_rect(response.rect);
                                        paint_location_pin(
                                            &marker,
                                            &self.pin_texture,
                                            egui::Rect::from_min_size(
                                                position.to_pos2() - egui::vec2(16.0, 31.0),
                                                Vec2::splat(32.0),
                                            ),
                                            LOCATION_PIN,
                                        );
                                    }
                                },
                            );
                        });
                        ui.label(
                            RichText::new("© OpenStreetMap contributors")
                                .size(10.0)
                                .color(MUTED),
                        );
                    });
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if ui
                        .add(
                            egui::Button::new("−")
                                .fill(MAP_BUTTON)
                                .stroke(Stroke::new(1.0, MAP_BUTTON_BORDER))
                                .min_size(Vec2::new(28.0, 28.0)),
                        )
                        .clicked()
                    {
                        let _ = self.map_memory.zoom_out();
                    }
                    if ui
                        .add(
                            egui::Button::new("+")
                                .fill(MAP_BUTTON)
                                .stroke(Stroke::new(1.0, MAP_BUTTON_BORDER))
                                .min_size(Vec2::new(28.0, 28.0)),
                        )
                        .clicked()
                    {
                        let _ = self.map_memory.zoom_in();
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .add(
                                egui::Button::new("지도 닫기")
                                    .fill(MAP_BUTTON)
                                    .stroke(Stroke::new(1.0, MAP_BUTTON_BORDER))
                                    .min_size(Vec2::new(80.0, 28.0)),
                            )
                            .clicked()
                        {
                            self.map_target = None;
                        }
                        if !read_only
                            && ui
                                .add_enabled(
                                    self.map_selection.is_some()
                                        && (matches!(target, MapTarget::Row(_))
                                            || self
                                                .rows
                                                .iter()
                                                .filter(|row| {
                                                    row.selected_for_location && bulk_eligible(row)
                                                })
                                                .count()
                                                >= 2),
                                    egui::Button::new(
                                        RichText::new(
                                            if matches!(target, MapTarget::SelectedImages) {
                                                "선택 이미지 저장"
                                            } else {
                                                "이 위치 사용"
                                            },
                                        )
                                        .color(WHITE),
                                    )
                                    .fill(PRIMARY_BUTTON)
                                    .stroke(Stroke::new(1.0, MAP_BUTTON_BORDER))
                                    .min_size(Vec2::new(100.0, 28.0)),
                                )
                                .clicked()
                        {
                            match target {
                                MapTarget::Row(index) => {
                                    self.rows[index].selected_location = self.map_selection;
                                    self.rows[index].status = Status::Pending;
                                    self.notice = if editable_image(&self.rows[index].path) {
                                        "위치를 선택했습니다. 저장하면 원본 이미지에 기록됩니다."
                                            .into()
                                    } else {
                                        "위치를 선택했습니다. 변환하면 결과 파일에 기록됩니다."
                                            .into()
                                    };
                                }
                                MapTarget::SelectedImages => {
                                    let mut indices = Vec::new();
                                    for (index, row) in self.rows.iter_mut().enumerate() {
                                        if row.selected_for_location && bulk_eligible(row) {
                                            row.selected_location = self.map_selection;
                                            row.status = Status::Pending;
                                            row.selected_for_location = false;
                                            indices.push(index);
                                        }
                                    }
                                    self.map_target = None;
                                    self.start_indices(indices);
                                }
                            }
                        }
                    });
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
        let map_was_open = self.map_target.is_some();
        self.main_panel(ui);
        if map_was_open != self.map_target.is_some() {
            ui.ctx()
                .send_viewport_cmd(egui::ViewportCommand::InnerSize(Vec2::new(
                    if self.map_target.is_some() {
                        MAP_WIDTH
                    } else {
                        BASE_WIDTH
                    },
                    if self.map_target.is_some() {
                        MAP_HEIGHT
                    } else {
                        BASE_HEIGHT
                    },
                )));
        }
        if self.busy {
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        }
    }
}

fn supported(path: &Path) -> bool {
    Kind::Mov.matches(path) || Kind::Heif.matches(path) || editable_image(path)
}

fn editable_image(path: &Path) -> bool {
    path.extension().is_some_and(|ext| {
        ["jpg", "jpeg", "png"]
            .iter()
            .any(|candidate| ext.eq_ignore_ascii_case(candidate))
    })
}

fn bulk_eligible(row: &Row) -> bool {
    !Kind::Mov.matches(&row.path)
        && matches!(&row.gps, Ok(None))
        && !(matches!(row.status, Status::Done(_)) && row.selected_location.is_some())
}

fn location_pin(ui: &mut egui::Ui, texture: &egui::TextureHandle, active: bool) -> egui::Response {
    let sense = if active {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(Vec2::new(18.0, 24.0), sense);
    let color = if active {
        LOCATION_PIN
    } else {
        Color32::from_rgb(190, 185, 178)
    };
    paint_location_pin(
        ui.painter(),
        texture,
        egui::Rect::from_center_size(rect.center(), Vec2::splat(18.0)),
        color,
    );
    response.on_hover_text(if active {
        "위치 보기"
    } else {
        "위치 정보 없음"
    })
}

fn paint_location_pin(
    painter: &egui::Painter,
    texture: &egui::TextureHandle,
    rect: egui::Rect,
    tint: Color32,
) {
    painter.image(
        texture.id(),
        rect,
        egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
        tint,
    );
}

fn file_icon(ui: &mut egui::Ui, is_video: bool) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(18.0), egui::Sense::hover());
    let frame = egui::Rect::from_min_max(
        rect.min + egui::vec2(1.0, 2.0),
        rect.max - egui::vec2(1.0, 2.0),
    );
    let (ink, fill) = if is_video {
        (
            Color32::from_rgb(167, 98, 70),
            Color32::from_rgb(249, 241, 236),
        )
    } else {
        (
            Color32::from_rgb(57, 123, 137),
            Color32::from_rgb(237, 246, 247),
        )
    };
    let painter = ui.painter();
    painter.rect_filled(frame, 2.0, fill);
    painter.rect_stroke(frame, 2.0, Stroke::new(1.1, ink), egui::StrokeKind::Inside);
    if is_video {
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
    } else {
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

fn failure_detail(error: &str) -> &str {
    let detail = error.split_once(": ").map_or(error, |(_, detail)| detail);
    let first_line = detail.lines().next().unwrap_or(error).trim();
    if first_line.is_empty() {
        error
    } else {
        first_line
    }
}

fn convert_all(paths: Vec<(usize, PathBuf, Option<Location>)>, sender: Sender<Progress>) {
    let mut ffmpeg: Option<Result<EmbeddedFfmpeg, String>> = None;
    let mut heif: Option<Result<EmbeddedHeif, String>> = None;
    for (index, path, location) in &paths {
        if editable_image(path) {
            if let Some(location) = location {
                let _ = sender.send(Progress::Started(*index));
                let started = Instant::now();
                let result = crate::update_original_image_location(path, *location);
                let _ = sender.send(Progress::Finished(
                    *index,
                    result.map(|_| started.elapsed().as_secs_f64()),
                ));
            } else {
                let _ = sender.send(Progress::Skipped(*index));
            }
            continue;
        }
        let kind = if Kind::Mov.matches(path) {
            Kind::Mov
        } else {
            Kind::Heif
        };
        let output = path.with_extension(kind.output_extension());
        if output.is_file() {
            if let Some(location) = location {
                let _ = sender.send(Progress::Started(*index));
                let started = Instant::now();
                let result = if matches!(kind, Kind::Mov) {
                    match ffmpeg.get_or_insert_with(EmbeddedFfmpeg::new) {
                        Ok(tool) => crate::update_output_location(
                            &output,
                            kind,
                            *location,
                            Some(tool.path()),
                        ),
                        Err(error) => Err(error.clone()),
                    }
                } else {
                    crate::update_output_location(&output, kind, *location, None)
                };
                let _ = sender.send(Progress::Finished(
                    *index,
                    result.map(|_| started.elapsed().as_secs_f64()),
                ));
            } else {
                let _ = sender.send(Progress::Skipped(*index));
            }
            continue;
        }
        let _ = sender.send(Progress::Started(*index));
        let started = Instant::now();
        let location = location.or_else(|| gps::read(path).ok().flatten());
        let result = if matches!(kind, Kind::Mov) {
            match ffmpeg.get_or_insert_with(EmbeddedFfmpeg::new) {
                Ok(tool) => convert_mov_with_location(path, tool.path(), location),
                Err(error) => Err(error.clone()),
            }
        } else {
            match heif.get_or_insert_with(EmbeddedHeif::new) {
                Ok(tool) => convert_heif_with_location(path, tool.path(), location),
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
