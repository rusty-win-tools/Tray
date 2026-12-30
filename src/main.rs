#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod area;
mod library;
mod utilities;

use area::{Area, Choice};
use library::{Desk, Library, Tool};
use pulse_ui::{
    self as pulse, Shell, eframe,
    egui::{self, *},
};
use std::{path::PathBuf, rc::Rc, thread, time::Duration};
use utilities::{Outcome, Request, Scan};

fn main() {
    pulse::run("Tray", App::new);
}

enum Dialog {
    Edit(Option<usize>, Tool),
    Remove(usize),
    Launch(Tool, bool),
}

enum RowAction {
    Edit(Tool),
    Launch(Tool),
    Show(Tool),
}

struct Work {
    status: &'static str,
    job: thread::JoinHandle<Result<Outcome, String>>,
}

struct App {
    shell: Shell,
    area: Rc<Area>,
    library: Library,
    load_error: Option<String>,
    page: usize,
    all: bool,
    query: String,
    discover_query: String,
    focus_search: bool,
    scan: Option<Scan>,
    work: Option<Work>,
    dialog: Option<Dialog>,
    error: Option<String>,
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>, shell: Shell) -> Self {
        let saved = Library::load(&shell.dir.join("tools.json"));
        let load_error = saved.as_ref().err().cloned();
        let library = saved.unwrap_or_default();
        Self {
            area: Area::new(cc, &library),
            library,
            shell,
            load_error,
            page: 0,
            all: false,
            query: String::new(),
            discover_query: String::new(),
            focus_search: true,
            scan: None,
            work: None,
            dialog: None,
            error: None,
        }
    }

    fn commit(&mut self, library: Library) -> Result<(), String> {
        library
            .save(&self.shell.dir.join("tools.json"))
            .map_err(|e| format!("Cannot save the library: {e}"))?;
        self.area.sync(&library);
        self.library = library;
        self.error = None;
        Ok(())
    }

    fn switch(&mut self, desk: Desk) {
        if self.library.active != desk {
            let mut next = self.library.clone();
            next.active = desk;
            if let Err(e) = self.commit(next) {
                self.error = Some(e);
                return;
            }
        }
        if let Some(scan) = &mut self.scan {
            for item in scan.found.iter_mut().filter(|item| !item.known) {
                item.tool.desks = Desk::ALL.map(|d| d == desk);
            }
        }
        self.page = 0;
        self.all = false;
        self.query.clear();
        self.focus_search = true;
    }

    fn edit(&mut self, tool: Tool) {
        let index = self.library.index(&tool.path);
        let draft = index.map_or(tool, |i| self.library.tools[i].clone());
        self.dialog = Some(Dialog::Edit(index, draft));
        self.error = None;
    }

    fn add_path(&mut self, path: PathBuf) {
        if let Err(e) = library::check_path(&path) {
            self.error = Some(e.into());
        } else {
            self.edit(Tool::new(path, self.library.active));
        }
    }

    fn start(&mut self, request: Request) {
        if self.work.is_some() {
            self.shell.notice("Finish the current operation first.");
            return;
        }
        self.error = None;
        let status = request.status();
        match thread::Builder::new()
            .name("Tray utility".into())
            .spawn(move || request.run())
        {
            Ok(job) => self.work = Some(Work { status, job }),
            Err(e) => self.error = Some(format!("Could not start this operation: {e}")),
        }
    }

    fn poll(&mut self) {
        if self
            .work
            .as_ref()
            .is_some_and(|work| work.job.is_finished())
        {
            let work = self.work.take().unwrap();
            match work
                .job
                .join()
                .unwrap_or_else(|_| Err("The utility operation stopped unexpectedly.".into()))
            {
                Ok(Outcome::Scanned(scan)) => self.scan = Some(scan),
                Ok(Outcome::OfferLaunch(tool)) => self.dialog = Some(Dialog::Launch(tool, true)),
                Ok(Outcome::Done(message)) => self.shell.notice(message),
                Err(e) => self.error = Some(e),
            }
        }
    }

    fn handle_input(&mut self, ctx: &Context, frame: &eframe::Frame) {
        for choice in self.area.take() {
            if matches!(choice, Choice::Exit) {
                ctx.send_viewport_cmd(ViewportCommand::Close);
            } else if self.dialog.is_some() || self.work.is_some() || self.load_error.is_some() {
                self.shell.notice("Finish the current step in Tray first.");
            } else {
                match choice {
                    Choice::Search => self.switch(self.library.active),
                    Choice::Switch(desk) => self.switch(desk),
                    Choice::Show(path) => {
                        if let Some(i) = self.library.index(&path) {
                            self.start(Request::Show(self.library.tools[i].clone()));
                        }
                    }
                    Choice::Exit => unreachable!(),
                }
            }
        }
        if self.dialog.is_some() || self.work.is_some() || self.load_error.is_some() {
            return;
        }
        let dropped = pulse::dropped(ctx);
        if dropped.len() > 1 {
            self.error =
                Some("Drop one executable at a time so you can review its contexts.".into());
        } else if let Some(path) = dropped.into_iter().next() {
            self.add_path(path);
            return;
        }
        let ctrl = |key| ctx.input_mut(|i| i.consume_key(Modifiers::CTRL, key));
        if ctrl(Key::N) {
            if let Some(path) = pick(frame) {
                self.add_path(path);
            }
        } else if ctrl(Key::H) {
            self.area.hide();
        } else if self.page == 1 && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::F5)) {
            self.start(Request::Scan(self.library.active));
        } else {
            for (key, desk) in [Key::Num1, Key::Num2, Key::Num3].into_iter().zip(Desk::ALL) {
                if ctrl(key) {
                    self.switch(desk);
                }
            }
        }
    }

    fn context_bar(&mut self, ui: &mut Ui) {
        let t = self.shell.t;
        pulse::panel(ui, t, |ui| {
            ui.horizontal(|ui| {
                let w = (ui.available_width() - 2. * ui.spacing().item_spacing.x) / 3.;
                for desk in Desk::ALL {
                    let count = self
                        .library
                        .tools
                        .iter()
                        .filter(|tool| tool.contains(desk))
                        .count();
                    let text = format!("{}   {count}", desk.name());
                    if ui
                        .add_sized(
                            [w, 42.],
                            Button::selectable(self.library.active == desk, text),
                        )
                        .clicked()
                    {
                        self.switch(desk);
                    }
                }
            });
            ui.label(pulse::small(t, "Context sets Tray’s right-click menu. Switching never starts, hides or closes other apps."));
        });
    }

    fn quick(&mut self, ui: &mut Ui) {
        let t = self.shell.t;
        self.context_bar(ui);
        let enter = ui
            .horizontal(|ui| {
                ui.checkbox(&mut self.all, "All saved");
                let response = pulse::search(
                    ui,
                    &mut self.query,
                    "Filter by name, path or context   ·   Ctrl+F",
                    ui.available_width() - 68.,
                );
                if std::mem::take(&mut self.focus_search) {
                    response.request_focus();
                }
                if pulse::glyph_button(ui, "\u{e711}", "Clear search").clicked() {
                    self.query.clear();
                }
                response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter))
            })
            .inner;
        let results = self
            .library
            .visible(self.all, &self.query)
            .collect::<Vec<_>>();
        if enter && let Some(tool) = results.first() {
            self.start(Request::Show((*tool).clone()));
            return;
        }
        if results.is_empty() {
            if !self.query.trim().is_empty() {
                pulse::empty(
                    ui,
                    t,
                    "\u{e721}",
                    "No matching utilities",
                    "Clear the filter or include all saved contexts.",
                );
            } else {
                pulse::empty(
                    ui,
                    t,
                    "\u{e8f1}",
                    "Choose your quick tools",
                    "Drop a local .exe here, add one above, or look for familiar utilities. You choose which contexts each tool belongs to.",
                );
                ui.horizontal_wrapped(|ui| {
                    if pulse::primary(ui, t, "Find tools").clicked() {
                        self.page = 1;
                    }
                    if !self.library.tools.is_empty() && ui.button("Edit saved tools").clicked() {
                        self.all = true;
                    }
                });
            }
            return;
        }
        ui.label(pulse::small(
            t,
            format!(
                "{} shown   ·   Show focuses a window first. Starting an executable always asks.",
                results.len()
            ),
        ));
        let mut action = None;
        ScrollArea::vertical()
            .id_salt(("saved", self.library.active as u8, self.all))
            .auto_shrink([false, false])
            .show_rows(ui, 62., results.len(), |ui, range| {
                for index in range {
                    let tool = results[index];
                    ui.horizontal(|ui| {
                        let w = (ui.available_width() - 246.).max(160.);
                        let response = ui
                            .allocate_ui_with_layout(
                                vec2(w, 62.),
                                Layout::top_down(Align::Min),
                                |ui| {
                                    pulse::item(
                                        ui,
                                        t,
                                        &tool.name,
                                        &format!("{}   ·   {}", tool.labels(), tool.path.display()),
                                        false,
                                    )
                                },
                            )
                            .inner
                            .on_hover_text(tool.path.display().to_string());
                        if ui.button("Edit").clicked() || response.clicked() {
                            action = Some(RowAction::Edit(tool.clone()));
                        }
                        if ui.button("Launch…").clicked() {
                            action = Some(RowAction::Launch(tool.clone()));
                        }
                        if pulse::primary(ui, t, "Show").clicked() {
                            action = Some(RowAction::Show(tool.clone()));
                        }
                    });
                }
            });
        if let Some(action) = action {
            match action {
                RowAction::Edit(tool) => self.edit(tool),
                RowAction::Launch(tool) => self.dialog = Some(Dialog::Launch(tool, false)),
                RowAction::Show(tool) => self.start(Request::Show(tool)),
            }
        }
    }

    fn discover(&mut self, ui: &mut Ui) {
        let t = self.shell.t;
        pulse::panel(ui, t, |ui| {
            ui.label(pulse::section("Find utilities on this PC"));
            ui.label("Look at visible applications, familiar utility processes and a few common installation paths. This isn’t a list of Windows tray icons.");
            ui.horizontal_wrapped(|ui| {
                if pulse::primary(
                    ui,
                    t,
                    if self.scan.is_some() {
                        "Refresh"
                    } else {
                        "Scan now"
                    },
                )
                .clicked()
                {
                    self.start(Request::Scan(self.library.active));
                }
                ui.label(pulse::small(
                    t,
                    "F5   ·   Nothing is saved or opened by scanning.",
                ));
            });
        });
        let Some(scan) = &self.scan else { return };
        for warning in &scan.warnings {
            ui.colored_label(t.warning, warning);
        }
        pulse::filter_bar(
            ui,
            t,
            &mut self.discover_query,
            "Filter suggestions by tool, path or context",
            &format!("{} found", scan.found.len()),
        );
        let results = scan
            .found
            .iter()
            .filter(|entry| entry.tool.matches(&self.discover_query))
            .collect::<Vec<_>>();
        if results.is_empty() {
            pulse::empty(
                ui,
                t,
                "\u{e721}",
                "No tools here",
                "Clear the filter, refresh after starting an app, or add its .exe manually.",
            );
        }
        let mut chosen = None;
        ScrollArea::vertical()
            .id_salt("discover")
            .auto_shrink([false, false])
            .show_rows(ui, 62., results.len(), |ui, range| {
                for i in range {
                    let item = results[i];
                    let tool = &item.tool;
                    let saved = self.library.index(&tool.path).is_some();
                    ui.horizontal(|ui| {
                        let label = tool.labels();
                        let w = (ui.available_width() - 200.).max(180.);
                        let response = ui
                            .allocate_ui_with_layout(
                                vec2(w, 62.),
                                Layout::top_down(Align::Min),
                                |ui| {
                                    pulse::item(
                                        ui,
                                        t,
                                        &format!("{}   ·   {label}", tool.name),
                                        &tool.path.to_string_lossy(),
                                        false,
                                    )
                                },
                            )
                            .inner
                            .on_hover_text(tool.path.display().to_string());
                        pulse::badge(ui, t, item.source.label());
                        if ui.button(if saved { "Edit" } else { "Add…" }).clicked()
                            || response.clicked()
                        {
                            chosen = Some(tool.clone());
                        }
                    });
                }
            });
        if let Some(tool) = chosen {
            self.edit(tool);
        }
    }

    fn modal(&mut self, ctx: &Context, frame: &eframe::Frame) {
        let Some(mut dialog) = self.dialog.take() else {
            return;
        };
        let t = self.shell.t;
        let mut next = None;
        let title = match &dialog {
            Dialog::Edit(Some(_), _) => "Edit utility",
            Dialog::Edit(None, _) => "Add utility",
            Dialog::Remove(_) => "Remove from Tray?",
            Dialog::Launch(_, _) => "Launch a program?",
        };
        let closed = pulse::dialog(ctx, t, title, |ui| {
            if let Some(message) = &self.error {
                ui.colored_label(t.danger, message);
            }
            match &mut dialog {
                Dialog::Edit(index, tool) => {
                    ui.label(pulse::small(t, "Display name"));
                    ui.add(
                        TextEdit::singleline(&mut tool.name)
                            .desired_width(f32::INFINITY)
                            .char_limit(56),
                    );
                    show_path(ui, &tool.path);
                    if ui.button("Choose another .exe…").clicked()
                        && let Some(path) = pick(frame)
                    {
                        tool.path = path;
                    }
                    ui.label(pulse::small(t, "Show on the right-click menu for"));
                    ui.horizontal_wrapped(|ui| {
                        for desk in Desk::ALL {
                            ui.checkbox(&mut tool.desks[desk as usize], desk.name());
                        }
                    });
                    ui.horizontal_wrapped(|ui| {
                        if pulse::primary(ui, t, "Save utility").clicked() {
                            tool.name = tool.name.trim().to_string();
                            let result = self.save_tool(*index, tool.clone());
                            match result {
                                Ok(()) => {
                                    self.shell.notice(format!(
                                        "Saved {} in {}.",
                                        tool.name,
                                        tool.labels()
                                    ));
                                    self.query.clear();
                                    return true;
                                }
                                Err(e) => self.error = Some(e),
                            }
                        }
                        if let Some(i) = *index
                            && ui.button("Remove…").clicked()
                        {
                            next = Some(Dialog::Remove(i));
                            return true;
                        }
                        ui.button("Cancel").clicked()
                    })
                    .inner
                }
                Dialog::Remove(index) => {
                    let mut library = self.library.clone();
                    let tool = library.tools.remove(*index);
                    ui.label(format!(
                        "Remove {} from all contexts? Its files and windows won’t change.",
                        tool.name
                    ));
                    ui.horizontal(|ui| {
                        if ui.button("Remove from Tray").clicked() {
                            match self.commit(library) {
                                Ok(()) => return true,
                                Err(e) => self.error = Some(e),
                            }
                        }
                        ui.button("Cancel").clicked()
                    })
                    .inner
                }
                Dialog::Launch(tool, no_window) => {
                    ui.label(pulse::section(&tool.name));
                    show_path(ui, &tool.path);
                    if *no_window {
                        ui.label("No accessible window matched this path. A background instance may already be running.");
                    }
                    ui.label("Start this file with no arguments? Check the path and only run programs you trust.");
                    ui.horizontal(|ui| {
                        if pulse::primary(ui, t, "Launch").clicked() {
                            self.start(Request::Launch(tool.clone()));
                            true
                        } else {
                            ui.button("Cancel").clicked()
                        }
                    })
                    .inner
                }
            }
        });
        if closed {
            self.dialog = next;
            if self.work.is_none() && !matches!(dialog, Dialog::Launch(_, _)) {
                self.error = None;
            }
        } else {
            self.dialog = Some(dialog);
        }
    }

    fn save_tool(&mut self, index: Option<usize>, tool: Tool) -> Result<(), String> {
        if index.is_none_or(|i| self.library.tools[i].path != tool.path) {
            utilities::verify_file(&tool.path)?;
        }
        let next = self.library.with_tool(index, tool)?;
        self.commit(next)
    }

    fn content(&mut self, ui: &mut Ui, frame: &eframe::Frame) {
        let t = self.shell.t;
        if let Some(message) = &self.load_error {
            ui.heading("Saved tools unavailable");
            ui.colored_label(t.warning, message);
            ui.label("Tray won’t overwrite this file. Fix it or move it aside, then retry.");
            let file = self.shell.dir.join("tools.json");
            show_path(ui, &file);
            if ui.button("Retry loading").clicked() {
                match Library::load(&file) {
                    Ok(library) => {
                        self.area.sync(&library);
                        self.library = library;
                        self.load_error = None;
                    }
                    Err(e) => self.load_error = Some(e),
                }
            }
            return;
        }
        if !self.area.available() {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(t.warning, "Windows notification area unavailable.");
                if ui.button("Retry icon").clicked() {
                    self.area.install();
                }
            });
        }
        if self.dialog.is_none()
            && let Some(message) = self.error.clone()
        {
            ui.horizontal_wrapped(|ui| {
                if ui.button("Dismiss").clicked() {
                    self.error = None;
                }
                ui.colored_label(t.danger, message);
            });
        }
        if let Some(work) = &self.work {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(work.status);
            });
        }
        ui.add_enabled_ui(self.work.is_none(), |ui| {
            pulse::header(
                ui,
                if self.page == 0 {
                    "Quick access"
                } else {
                    "Find tools"
                },
                |ui| {
                    if pulse::primary(ui, t, "Add .exe…").clicked()
                        && let Some(path) = pick(frame)
                    {
                        self.add_path(path);
                    }
                    if ui
                        .add_enabled(self.area.available(), Button::new("Hide to tray"))
                        .on_hover_text("Ctrl+H   ·   Close the window to exit instead")
                        .clicked()
                    {
                        self.area.hide();
                    }
                },
            );
            if self.page == 0 {
                self.quick(ui);
            } else {
                self.discover(ui);
            }
        });
    }
}

fn pick(frame: &eframe::Frame) -> Option<PathBuf> {
    rfd::FileDialog::new()
        .set_parent(frame)
        .set_title("Choose a utility")
        .add_filter("Windows programs", &["exe"])
        .pick_file()
}

fn show_path(ui: &mut Ui, path: &std::path::Path) {
    ScrollArea::vertical().max_height(86.).show(ui, |ui| {
        ui.add(
            Label::new(RichText::new(path.to_string_lossy()).monospace())
                .wrap()
                .selectable(true),
        );
    });
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        self.poll();
        self.handle_input(ctx, frame);
        self.shell.nav(
            ctx,
            &mut self.page,
            &[("\u{e8f1}", "Quick access"), ("\u{e721}", "Find tools")],
            "Ctrl+1 / 2 / 3   Context\nCtrl+N   Add utility\nCtrl+H   Hide to tray",
        );
        pulse::body(self.shell.t).show(ctx, |ui| self.content(ui, frame));
        self.modal(ctx, frame);
        self.shell.finish(ctx);
        if self.work.is_some() {
            ctx.request_repaint_after(Duration::from_millis(80));
        }
    }
}

impl Drop for App {
    fn drop(&mut self) {
        if let Some(work) = self.work.take() {
            let _ = work.job.join();
        }
    }
}
