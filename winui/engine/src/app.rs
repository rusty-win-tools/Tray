use anyhow::{Context, Result, bail, ensure};
use rusty_tray_engine::{
    library::{Desk, Library, Tool, check_path},
    utilities::{Outcome, Request, Scan, verify_file},
};
use serde_json::{Value, json};
use std::{
    fs::File,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

#[derive(Default)]
pub struct Engine {
    state: Option<State>,
}

struct State {
    file: PathBuf,
    _lock: File,
    library: Library,
    scan: Option<Scan>,
    ticket: u64,
    pending: Option<Tool>,
}

fn path(request: &Value, key: &str) -> Result<PathBuf> {
    let value = PathBuf::from(request[key].as_str().context("Choose an executable.")?);
    check_path(&value).map_err(anyhow::Error::msg)?;
    Ok(value)
}

fn check_executable(path: &Path) -> Result<()> {
    use std::os::windows::fs::MetadataExt;
    use windows_sys::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_REPARSE_POINT, GetDriveTypeW};
    check_path(path).map_err(anyhow::Error::msg)?;
    let name = path.to_str().context("Choose a Unicode path.")?;
    let root = [name.as_bytes()[0] as u16, 58, 92, 0];
    ensure!(
        matches!(unsafe { GetDriveTypeW(root.as_ptr()) }, 2 | 3),
        "Choose a local fixed or removable drive."
    );
    for part in path.ancestors().collect::<Vec<_>>().into_iter().rev() {
        let info = part
            .symlink_metadata()
            .context("Cannot access the selected .exe.")?;
        ensure!(
            info.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0,
            "Use a local file without links, junctions or placeholders."
        );
        if part == path {
            ensure!(
                info.is_file() && info.len() != 0,
                "Choose a non-empty executable file."
            );
        }
    }
    verify_file(path).map_err(anyhow::Error::msg)
}

fn load(file: &Path) -> Result<Library> {
    Library::load(file)
        .map_err(anyhow::Error::msg)
        .context("Could not read tools.json. Restore a valid library before editing.")
}

impl State {
    fn open(dir: PathBuf) -> Result<Self> {
        let lock = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(dir.join("tools.lock"))?;
        lock.try_lock()
            .context("Close the other Tray preview to use this library.")?;
        let file = dir.join("tools.json");
        let library = load(&file)?;
        Ok(Self {
            file,
            _lock: lock,
            library,
            scan: None,
            pending: None,
            ticket: 0,
        })
    }

    fn verify(&self) -> Result<()> {
        ensure!(
            load(&self.file)? == self.library,
            "The saved library changed on disk. Reopen Tray before continuing."
        );
        Ok(())
    }

    fn commit(&mut self, next: Library) -> Result<Value> {
        self.verify()?;
        next.save(&self.file)
            .context("Could not save the library.")?;
        self.library = next;
        self.pending = None;
        Ok(json!(true))
    }

    fn index(&self, path: &Path) -> Result<usize> {
        self.library
            .index(path)
            .context("This utility is no longer saved.")
    }

    fn list(&self, request: &Value) -> Value {
        let library = &self.library;
        let query = request["query"].as_str().unwrap_or_default();
        let items = library
            .visible(request["all"] == true, query)
            .collect::<Vec<_>>();
        let menu = library.visible(false, "").collect::<Vec<_>>();
        let contexts = Desk::ALL.map(|desk| json!({"name":desk.name(),"count":library.tools.iter().filter(|t| t.contains(desk)).count()}));
        json!({"active":library.active,"count":library.tools.len(),"contexts":contexts,"items":items,
            "menu":menu,"pid":std::process::id()})
    }

    fn discover(&mut self, request: &Value) -> Result<Value> {
        if request["op"] == "scan" {
            ensure!(
                request["requested"] == true,
                "Choose Scan now to look for utilities."
            );
            let Outcome::Scanned(results) = Request::Scan(self.library.active)
                .run()
                .map_err(anyhow::Error::msg)?
            else {
                bail!("Tool discovery did not finish.");
            };
            self.scan = Some(results);
        }
        let Some(scan) = &self.scan else {
            return Ok(json!({"scanned":false,"items":[],"warnings":[]}));
        };
        let query = request["query"].as_str().unwrap_or_default();
        let rows = scan.found.iter().filter(|c| c.tool.matches(query)).map(|candidate| {
            let saved = self.library.index(&candidate.tool.path);
            let tool = saved.map_or(&candidate.tool, |i| &self.library.tools[i]);
            json!({"tool":tool,"source":candidate.source.label(),"saved":saved.is_some(),"known":candidate.known})
        }).collect::<Vec<_>>();
        Ok(json!({"items":rows,"scanned":true,"warnings":scan.warnings}))
    }

    fn save_tool(&mut self, request: &Value) -> Result<Value> {
        let editing = if request["previous"].is_null() {
            None
        } else {
            Some(self.index(&path(request, "previous")?)?)
        };
        let tool = Tool {
            name: request["name"]
                .as_str()
                .unwrap_or_default()
                .trim()
                .to_owned(),
            path: path(request, "path")?,
            desks: serde_json::from_value(request["desks"].clone())
                .context("Choose the utility's contexts.")?,
        };
        if editing.is_none_or(|i| self.library.tools[i].path != tool.path) {
            check_executable(&tool.path)?;
        }
        self.commit(
            self.library
                .with_tool(editing, tool)
                .map_err(anyhow::Error::msg)?,
        )
    }

    fn prepare(&mut self, request: &Value) -> Result<Value> {
        self.pending = None;
        self.verify()?;
        let tool = self.library.tools[self.index(&path(request, "path")?)?].clone();
        check_executable(&tool.path)?;
        let show = request["op"] == "show";
        if show {
            match Request::Show(tool.clone())
                .run()
                .map_err(anyhow::Error::msg)?
            {
                Outcome::Done(message) => return Ok(json!({"message":message})),
                Outcome::OfferLaunch(_) => {}
                _ => bail!("Unexpected window result."),
            }
        }
        self.ticket += 1;
        let response =
            json!({"ticket":self.ticket,"path":tool.path,"name":tool.name,"noWindow":show});
        self.pending = Some(tool);
        Ok(response)
    }

    fn launch(&mut self, request: &Value) -> Result<Value> {
        let tool = self
            .pending
            .take()
            .context("Review this utility again before starting it.")?;
        ensure!(
            request["confirmed"] == true
                && request["ticket"] == self.ticket
                && path(request, "path")? == tool.path,
            "The launch request changed. Review the saved path again."
        );
        self.verify()?;
        check_executable(&tool.path)?;
        // A utility must never inherit the WinUI engine's JSON-line pipes.
        Command::new(&tool.path)
            .current_dir(tool.path.parent().context("Missing executable folder.")?)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .with_context(|| format!("Cannot start {}.", tool.name))?;
        Ok(json!(format!("Started {}.", tool.name)))
    }

    fn handle(&mut self, request: &Value) -> Result<Value> {
        match request["op"].as_str().unwrap_or_default() {
            "list" => Ok(self.list(request)),
            "draft" => {
                let paths: Vec<PathBuf> = serde_json::from_value(request["paths"].clone())?;
                ensure!(paths.len() == 1, "Choose one local .exe at a time.");
                let path = paths.into_iter().next().context("Choose an executable.")?;
                check_executable(&path)?;
                let index = self.library.index(&path);
                let tool = index.map_or_else(
                    || Tool::new(path, self.library.active),
                    |i| self.library.tools[i].clone(),
                );
                Ok(json!({"tool":tool,"saved":index.is_some()}))
            }
            "switch" => {
                let desk: Desk = serde_json::from_value(request["desk"].clone())?;
                let mut next = self.library.clone();
                next.active = desk;
                self.commit(next)?;
                if let Some(scan) = &mut self.scan {
                    for candidate in scan.found.iter_mut().filter(|c| !c.known) {
                        candidate.tool.desks = Desk::ALL.map(|value| value == desk);
                    }
                }
                Ok(json!(true))
            }
            "scan" | "candidates" => self.discover(request),
            "forgetScan" => {
                self.scan = None;
                Ok(json!(true))
            }
            "save" => self.save_tool(request),
            "remove" => {
                let mut next = self.library.clone();
                next.tools.remove(self.index(&path(request, "path")?)?);
                self.commit(next)
            }
            "show" | "preview" => self.prepare(request),
            "launch" => self.launch(request),
            "cancel" => {
                self.pending = None;
                Ok(json!(true))
            }
            _ => bail!("Unknown Tray action."),
        }
    }
}

impl Engine {
    pub fn handle(&mut self, request: &Value) -> Result<Value> {
        if self.state.is_none() {
            self.state = Some(State::open(crate::data_dir()?)?);
        }
        self.state
            .as_mut()
            .context("Library unavailable.")?
            .handle(request)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn fixture(name: &str, run: impl FnOnce(&mut State, &Path) -> Result<()>) -> Result<()> {
        let dir = std::env::current_dir()?.join(format!(".tray-{name}-{}", std::process::id()));
        fs::create_dir(&dir)?;
        let path = dir.join("sample.exe");
        fs::write(&path, b"fixture only")?;
        let mut state = State::open(dir.clone())?;
        state
            .handle(&json!({"op":"save","path":path,"desks":[true,false,true],"name":"Sample"}))?;
        run(&mut state, &path)?;
        drop(state);
        fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn incoming_utility_is_a_single_validated_draft_only() -> Result<()> {
        fixture("draft", |state, path| {
            let another = path.with_file_name("another.exe");
            fs::write(&another, b"synthetic only")?;
            let review = state.handle(&json!({"op":"draft","paths":[&another]}))?;
            assert_eq!(review["saved"], false);
            assert_eq!(review["tool"]["name"], "another");
            assert!(
                state
                    .handle(&json!({"op":"draft","paths":[path,&another]}))
                    .is_err()
            );
            assert!(
                state
                    .handle(&json!({"op":"draft","paths":[path.with_extension("lnk")]}))
                    .is_err()
            );
            fs::write(&another, b"")?;
            assert!(
                state
                    .handle(&json!({"op":"draft","paths":[&another]}))
                    .is_err()
            );
            assert_eq!(state.library.tools.len(), 1);
            assert!(state.pending.is_none() && state.scan.is_none());
            Ok(())
        })
    }

    #[test]
    fn all_saved_does_not_change_menu_or_trigger_discovery() -> Result<()> {
        fixture("contexts", |state, path| {
            state.handle(&json!({"op":"switch","desk":"Gaming"}))?;
            let all = state.handle(&json!({"op":"list","all":true,"query":"sample work"}))?;
            assert_eq!(all["items"][0]["path"], json!(path));
            assert_eq!(all["menu"], json!([]));
            assert_eq!(state.handle(&json!({"op":"candidates"}))?["scanned"], false);
            assert_eq!(load(&state.file)?.active, Desk::Gaming);
            state.handle(&json!({"op":"remove","path":path}))?;
            assert!(path.exists());
            Ok(())
        })
    }

    #[test]
    fn canceled_and_changed_launch_requests_are_never_reused() -> Result<()> {
        fixture("preview", |state, path| {
            let preview = state.handle(&json!({"op":"preview","path":path}))?;
            state.handle(&json!({"op":"cancel"}))?;
            assert!(state.pending.is_none());
            assert!(state.handle(&json!({"op":"launch","path":path,"ticket":preview["ticket"],"confirmed":false})).is_err());
            state.handle(&json!({"op":"preview","path":path}))?;
            state.handle(&json!({"op":"switch","desk":"Work"}))?;
            assert!(state.pending.is_none());
            fs::write(&state.file, b"invalid")?;
            assert!(state.handle(&json!({"op":"remove","path":path})).is_err());
            assert_eq!(fs::read(&state.file)?, b"invalid");
            Ok(())
        })
    }
}
