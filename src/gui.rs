use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Instant;

use serde_json::json;
use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
use tao::window::WindowBuilder;
use wry::{DragDropEvent, WebViewBuilder};

use crate::{convert_heif, convert_mov, EmbeddedFfmpeg, EmbeddedHeif, Kind};

enum UserEvent {
    PickFiles,
    PickFolder,
    AddPaths(Vec<PathBuf>),
    Remove(usize),
    Clear,
    Start,
    Started(usize),
    Finished(usize, Result<f64, String>),
}

struct Row {
    path: PathBuf,
    status: &'static str,
    detail: String,
}

pub fn run() -> Result<(), String> {
    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let window = WindowBuilder::new()
        .with_title("mov2mp4")
        .with_inner_size(LogicalSize::new(960.0, 650.0))
        .with_min_inner_size(LogicalSize::new(780.0, 600.0))
        .build(&event_loop)
        .map_err(|error| format!("창을 열 수 없습니다: {error}"))?;

    let ipc_proxy = event_loop.create_proxy();
    let drop_proxy = event_loop.create_proxy();
    let worker_proxy = event_loop.create_proxy();
    let webview = WebViewBuilder::new()
        .with_html(include_str!("../ui/app.html"))
        .with_ipc_handler(move |request| {
            let Ok(value) = serde_json::from_str::<serde_json::Value>(request.body()) else {
                return;
            };
            let event = match value.get("type").and_then(|v| v.as_str()) {
                Some("pickFiles") => Some(UserEvent::PickFiles),
                Some("pickFolder") => Some(UserEvent::PickFolder),
                Some("remove") => value.get("index").and_then(|v| v.as_u64()).map(|v| UserEvent::Remove(v as usize)),
                Some("clear") => Some(UserEvent::Clear),
                Some("start") => Some(UserEvent::Start),
                _ => None,
            };
            if let Some(event) = event {
                let _ = ipc_proxy.send_event(event);
            }
        })
        .with_drag_drop_handler(move |event| {
            if let DragDropEvent::Drop { paths, .. } = event {
                let _ = drop_proxy.send_event(UserEvent::AddPaths(paths));
            }
            true
        })
        .build(&window)
        .map_err(|error| format!("화면을 표시할 수 없습니다: {error}. Microsoft Edge WebView2 Runtime이 설치되어 있는지 확인하세요."))?;

    let mut rows: Vec<Row> = Vec::new();
    let mut busy = false;
    let mut notice = String::new();
    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        match event {
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => *control_flow = ControlFlow::Exit,
            Event::UserEvent(user_event) => {
                match user_event {
                    UserEvent::PickFiles if !busy => {
                        if let Some(paths) = rfd::FileDialog::new()
                            .add_filter("변환 가능한 파일", &["mov", "heic", "heif"])
                            .pick_files() {
                            add_paths(&mut rows, paths, &mut notice);
                        }
                    }
                    UserEvent::PickFolder if !busy => {
                        if let Some(folder) = rfd::FileDialog::new().pick_folder() {
                            add_paths(&mut rows, vec![folder], &mut notice);
                        }
                    }
                    UserEvent::AddPaths(paths) if !busy => add_paths(&mut rows, paths, &mut notice),
                    UserEvent::Remove(index) if !busy => {
                        if index < rows.len() { rows.remove(index); }
                    }
                    UserEvent::Clear if !busy => { rows.clear(); notice.clear(); }
                    UserEvent::Start if !busy && !rows.is_empty() => {
                        busy = true;
                        notice.clear();
                        for row in &mut rows {
                            row.status = "대기 중";
                            row.detail.clear();
                        }
                        let paths = rows.iter().map(|row| row.path.clone()).collect();
                        let proxy = worker_proxy.clone();
                        thread::spawn(move || convert_all(paths, proxy));
                    }
                    UserEvent::Started(index) => {
                        if let Some(row) = rows.get_mut(index) { row.status = "변환 중"; }
                    }
                    UserEvent::Finished(index, result) => {
                        if let Some(row) = rows.get_mut(index) {
                            match result {
                                Ok(seconds) => {
                                    row.status = "완료";
                                    row.detail = format!("{seconds:.2}초");
                                }
                                Err(error) => {
                                    row.status = "실패";
                                    row.detail = error;
                                }
                            }
                        }
                        if rows.iter().all(|row| row.status == "완료" || row.status == "실패") {
                            busy = false;
                            let failed = rows.iter().filter(|row| row.status == "실패").count();
                            notice = if failed == 0 { "모든 파일의 변환이 완료되었습니다.".into() }
                                else { format!("{}개 파일을 변환하지 못했습니다. 목록에서 이유를 확인하세요.", failed) };
                        }
                    }
                    _ => {}
                }
                render(&webview, &rows, busy, &notice);
            }
            _ => {}
        }
    });
}

fn add_paths(rows: &mut Vec<Row>, paths: Vec<PathBuf>, notice: &mut String) {
    let mut files = Vec::new();
    for path in paths {
        if path.is_dir() {
            match fs::read_dir(&path) {
                Ok(entries) => {
                    files.extend(entries.filter_map(Result::ok).map(|entry| entry.path()).filter(|file| file.is_file() && supported(file)));
                }
                Err(error) => *notice = format!("폴더를 읽을 수 없습니다: {error}"),
            }
        } else if path.is_file() && supported(&path) {
            files.push(path);
        }
    }
    files.sort();
    files.dedup();
    let before = rows.len();
    for path in files {
        if !rows.iter().any(|row| row.path == path) {
            rows.push(Row { path, status: "대기 중", detail: String::new() });
        }
    }
    if rows.len() == before && notice.is_empty() {
        *notice = "새로 추가할 MOV, HEIC, HEIF 파일이 없습니다.".into();
    } else if rows.len() > before {
        notice.clear();
    }
}

fn supported(path: &Path) -> bool {
    Kind::Mov.matches(path) || Kind::Heif.matches(path)
}

fn convert_all(paths: Vec<PathBuf>, proxy: EventLoopProxy<UserEvent>) {
    let mut ffmpeg: Option<Result<EmbeddedFfmpeg, String>> = None;
    let mut heif: Option<Result<EmbeddedHeif, String>> = None;
    for (index, path) in paths.iter().enumerate() {
        let _ = proxy.send_event(UserEvent::Started(index));
        let started = Instant::now();
        let result = if Kind::Mov.matches(path) {
            let tool = ffmpeg.get_or_insert_with(EmbeddedFfmpeg::new);
            match tool {
                Ok(tool) => convert_mov(path, tool.path()),
                Err(error) => Err(error.clone()),
            }
        } else {
            let tool = heif.get_or_insert_with(EmbeddedHeif::new);
            match tool {
                Ok(tool) => convert_heif(path, tool.path()),
                Err(error) => Err(error.clone()),
            }
        };
        let result = result.map(|_| started.elapsed().as_secs_f64());
        let _ = proxy.send_event(UserEvent::Finished(index, result));
    }
}

fn render(webview: &wry::WebView, rows: &[Row], busy: bool, notice: &str) {
    let items: Vec<_> = rows.iter().enumerate().map(|(index, row)| {
        let name = row.path.file_name().unwrap_or_default().to_string_lossy().to_string();
        let kind = if Kind::Mov.matches(&row.path) { "MOV" } else if row.path.extension().is_some_and(|e| e.eq_ignore_ascii_case("heic")) { "HEIC" } else { "HEIF" };
        let target = if kind == "MOV" { "MP4" } else { "JPG" };
        let size = fs::metadata(&row.path).map(|meta| meta.len()).unwrap_or(0);
        json!({"index": index, "name": name, "path": row.path.to_string_lossy(), "kind": kind, "target": target, "size": size, "status": row.status, "detail": row.detail})
    }).collect();
    let state = json!({"items": items, "busy": busy, "notice": notice});
    let _ = webview.evaluate_script(&format!("window.setState({state});"));
}
