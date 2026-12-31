//! What a project runs in. A library describes a host, such as Neovim, with annotated Lua
//! files. The checker itself knows only Lua, and what the libraries of a project tell it.
use super::globals::{Described, Standard};
use super::finding::Levels;
use crate::manifest::{self, Lib, Manifest};
use crate::plugins::{self, Plugins};
use crate::{Error, Result, bail, builtin, deps, files, nvim, registry};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, OnceLock};

/// A library that this program carries.
struct Shipped {
    name: &'static str,
    manifest: &'static str,
    /// The file that describes the host, and the name that stands for its path.
    file: (&'static str, &'static str),
    /// What only one release of the host says, from old to new.
    releases: &'static [Release],
    /// A Lua function of the host that decodes a JSON text, with null as nil.
    json_decoder: &'static str,
    /// A command that runs a Lua file in the host.
    command: &'static str,
    /// The Lua that says what `nvl test` does for each case there, a `nvl.test.Host`.
    test: &'static str,
}

/// A file that describes one release of a host.
struct Release {
    file: (&'static str, &'static str),
    /// A file that this release and each later one has, from a folder with sources of the host.
    marker: &'static str,
}

/// Neovim keeps the news of each release before its own.
const NEOVIM_RELEASES: [Release; 5] = [
    Release {
        file: ("<neovim-0.10>", include_str!("../../libs/neovim/neovim-0.10.lua")),
        marker: "../doc/news-0.9.txt",
    },
    Release {
        file: ("<neovim-0.11>", include_str!("../../libs/neovim/neovim-0.11.lua")),
        marker: "../doc/news-0.10.txt",
    },
    Release {
        file: ("<neovim-0.12>", include_str!("../../libs/neovim/neovim-0.12.lua")),
        marker: "../doc/news-0.11.txt",
    },
    Release {
        file: ("<neovim-0.13>", include_str!("../../libs/neovim/neovim-0.13.lua")),
        marker: "../doc/news-0.12.txt",
    },
    Release {
        file: ("<neovim-0.14>", include_str!("../../libs/neovim/neovim-0.14.lua")),
        marker: "../doc/news-0.13.txt",
    },
];

const SHIPPED: [Shipped; 1] = [Shipped {
    name: "neovim",
    manifest: include_str!("../../libs/neovim/nvelope.json"),
    file: ("<neovim>", include_str!("../../libs/neovim/neovim.lua")),
    releases: &NEOVIM_RELEASES,
    json_decoder: "function(text) return vim.json.decode(text, { luanil = { object = true, array = true } }) end",
    command: "nvim --clean -l",
    test: include_str!("../../libs/neovim/host.lua"),
}];

/// How `nvl test` uses a host.
pub struct Host {
    pub command: &'static str,
    pub test: &'static str,
}

/// The host where the libraries `libs` are, when this program knows one.
pub fn host_of(libs: &[String]) -> Option<Host> {
    let Shipped { command, test, .. } = shipped(libs)?;
    Some(Host { command, test })
}

fn shipped(libs: &[String]) -> Option<Shipped> {
    SHIPPED.into_iter().find(|shipped| libs.iter().any(|name| name == shipped.name))
}

/// The Lua function that decodes JSON where the libraries `libs` are.
pub fn json_decoder(libs: &[String]) -> Option<&'static str> {
    shipped(libs).map(|shipped| shipped.json_decoder)
}

/// The files that say what the libraries of a project are, by path.
type Inputs = BTreeMap<String, Option<Arc<[u8]>>>;

/// The libraries of a project, and Lua itself.
pub struct Libraries {
    inputs: Inputs,
    pub standard: Standard,
    /// The folders of the project that hold a library, and not the project's own code.
    pub folders: Vec<String>,
    /// The folders with more Lua sources of the hosts, which `require` finds too.
    pub sources: Vec<String>,
    /// The folders with the modules of installed plugins, which say nothing about the host.
    pub plugins: Vec<String>,
    /// Where those are, for a project that uses them.
    installed: Option<Plugins>,
    /// The fields that a host calls, by the end of the path of their file.
    called: BTreeMap<String, Vec<String>>,
    /// The folders that only an application has.
    applications: Vec<String>,
    /// The levels that the project gives to the findings.
    pub levels: Levels,
}

/// Replaces each `${NAME}` with that variable of the environment.
fn expand(text: &str) -> Result<String> {
    let mut out = String::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once("${") {
        let Some((name, more)) = after.split_once('}') else { break };
        let Some(value) = nvim::variable(name) else { bail!("{name} is not set") };
        out += before;
        out += &value;
        rest = more;
    }
    Ok(out + rest)
}

fn read_input(inputs: &mut Inputs, path: String) -> Result<Option<Arc<[u8]>>> {
    let text = files::read(Path::new(&path))?.map(Arc::from);
    inputs.insert(path, text.clone());
    Ok(text)
}

impl Libraries {
    /// The libraries that the manifest of a project names.
    pub fn of(root: &str) -> Result<Libraries> {
        const WHAT: &str = "nvelope.json";
        let mut inputs = Inputs::new();
        let manifest = match read_input(&mut inputs, format!("{root}/nvelope.json"))? {
            Some(text) => manifest::decode(&text, WHAT)?,
            None => Value::Object(Default::default()),
        };
        let names = manifest::libs(&manifest, WHAT)?;
        let mut out = Libraries::named(root, &names, &Manifest::read(&manifest, WHAT)?)?;
        out.add_release(&names);
        if names.iter().any(|name| name == plugins::LIBRARY) {
            let installed = Plugins::of(Path::new(root))?;
            out.plugins = installed.folders()?;
            out.installed = Some(installed);
        }
        out.levels = manifest::diagnostics(&manifest, WHAT)?;
        out.inputs.extend(inputs);
        Ok(out)
    }

    /// The libraries with these names. Some can be folders below `root`, or dependencies of the
    /// project there. What a user installed is not among them, because a build must give the
    /// same on every machine.
    pub fn named(root: &str, names: &[String], project: &Manifest) -> Result<Libraries> {
        let mut out = Libraries {
            inputs: Inputs::new(),
            standard: Standard::new(vec![Described::carried("<std>", include_str!("std.lua"))]),
            folders: Vec::new(),
            sources: Vec::new(),
            plugins: Vec::new(),
            installed: None,
            called: BTreeMap::new(),
            applications: Vec::new(),
            levels: Levels::default(),
        };
        for builtin in builtin::all().filter(|builtin| builtin.is_for(names)) {
            // A module of the project hides the built-in one. An example is nvelope itself.
            let module = format!("{root}/lua/{}", builtin.name.replace('.', "/"));
            let file = read_input(&mut out.inputs, format!("{module}.lua"))?;
            if file.or(read_input(&mut out.inputs, format!("{module}/init.lua"))?).is_none() {
                out.standard.add(Described::carried(builtin.path, builtin.source));
            }
        }
        for (name, i) in names.iter().zip(1..).filter(|(name, _)| *name != plugins::LIBRARY) {
            if let Some(shipped) = SHIPPED.iter().find(|shipped| shipped.name == name) {
                out.standard.add(Described::carried(shipped.file.0, shipped.file.1));
                let manifest = manifest::decode(shipped.manifest.as_bytes(), name)?;
                out.add(name, "", manifest::lib(&manifest, name)?)?;
                continue;
            }
            if project.section_of(name).is_some() {
                let Some(folder) = deps::vendored_folder(Path::new(root), name)? else {
                    bail!("nvelope.json: .libs[{i}]: the dependency {name:?} is not installed: run `nvl install`");
                };
                out.add_folder(name, format!("{root}/{folder}"))?;
                continue;
            }
            let folder = files::absolute(&Path::new(root).join(name))?;
            if !name.contains('/') || !Path::new(&folder).is_dir() {
                let shipped = SHIPPED.map(|shipped| format!("{:?}", shipped.name)).join(", ");
                bail!(
                    "nvelope.json: .libs[{i}]: no library {name:?}: expected {shipped}, {:?}, a dependency, or a \
                     folder such as \"./types\"",
                    plugins::LIBRARY
                );
            }
            out.add_folder(name, folder)?;
        }
        Ok(out)
    }

    /// Adds what only the installed release of a host says. A build does not use it, because it
    /// has to give the same with each release.
    fn add_release(&mut self, names: &[String]) {
        let has = |marker: &str| self.sources.iter().any(|folder| Path::new(folder).join(marker).exists());
        let releases = shipped(names).map_or(&[][..], |shipped| shipped.releases);
        if let Some(release) = releases.iter().rev().find(|release| has(release.marker)) {
            self.standard.add(Described::carried(release.file.0, release.file.1));
        }
    }

    fn add_folder(&mut self, name: &str, folder: String) -> Result<()> {
        for path in files::lua_files(Path::new(&folder), |_| true)? {
            let path = format!("{folder}/{path}");
            let text = read_input(&mut self.inputs, path.clone())?;
            let text = text.unwrap_or_default();
            let source = registry::source_of(&text).map(Arc::from);
            self.standard.add(Described::new(path, source.unwrap_or(text)));
        }
        let settings = match read_input(&mut self.inputs, format!("{folder}/nvelope.json"))? {
            Some(text) => {
                let what = format!("{name}/nvelope.json");
                manifest::lib(&manifest::decode(&text, &what)?, &what)?
            }
            None => Lib::default(),
        };
        self.add(name, &folder, settings)?;
        self.folders.push(folder);
        Ok(())
    }

    fn add(&mut self, name: &str, folder: &str, settings: Lib) -> Result<()> {
        for source in &settings.sources {
            let source = expand(source).map_err(|Error(problem)| Error(format!("library {name}: {source}: {problem}")))?;
            self.sources.push(files::absolute(&Path::new(folder).join(source))?);
        }
        for (path, fields) in settings.called {
            self.called.entry(path).or_default().extend(fields);
        }
        self.applications.extend(settings.application);
        Ok(())
    }

    /// Whether a file that says what the libraries are is not as it was.
    pub fn are_outdated(&self) -> Result<bool> {
        for (path, text) in &self.inputs {
            if files::read(Path::new(path))?.as_deref() != text.as_deref() {
                return Ok(true);
            }
        }
        if let Some(installed) = &self.installed
            && installed.folders()? != self.plugins
        {
            return Ok(true);
        }
        for folder in &self.folders {
            let paths = files::lua_files(Path::new(folder), |_| true)?;
            if paths.iter().any(|path| !self.inputs.contains_key(&format!("{folder}/{path}"))) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Whether a file belongs to a library of the project, and not to its own code.
    pub fn has_file(&self, path: &str) -> bool {
        is_below(&self.folders, path)
    }

    /// Whether a file is a module of an installed plugin.
    pub fn has_plugin_file(&self, path: &str) -> bool {
        is_below(&self.plugins, path)
    }

    /// Whether a file is one of the sources that a host brings.
    pub fn has_source(&self, path: &str) -> bool {
        is_below(&self.sources, path)
    }

    /// Whether other projects can vendor this one. A user installs an application, so only one
    /// copy of it runs. An example is a Neovim plugin with a `plugin/` folder.
    pub fn is_vendorable(&self, root: &str) -> bool {
        !self.applications.iter().any(|folder| Path::new(root).join(folder).is_dir())
    }

    /// Whether a host calls the field without a read in the project. An example is the `check`
    /// of a `health.lua`, which Neovim's `:checkhealth` calls.
    pub fn calls(&self, path: &str, field: &[u8]) -> bool {
        self.called.iter().any(|(end, fields)| {
            let is_there = path.strip_suffix(&**end).is_some_and(|rest| rest.is_empty() || rest.ends_with('/'));
            is_there && fields.iter().any(|name| name.as_bytes() == field)
        })
    }
}

fn is_below(folders: &[String], path: &str) -> bool {
    folders.iter().any(|folder| path.strip_prefix(&**folder).is_some_and(|rest| rest.starts_with('/')))
}

/// The library of this program that declares a global which the project does not know.
pub fn offered(global: &str) -> Option<&'static str> {
    static DESCRIBED: OnceLock<[Described; SHIPPED.len()]> = OnceLock::new();
    let described = DESCRIBED.get_or_init(|| SHIPPED.map(|shipped| Described::carried(shipped.file.0, shipped.file.1)));
    std::iter::zip(&SHIPPED, described).find(|(_, described)| described.declares(global)).map(|(shipped, _)| shipped.name)
}
