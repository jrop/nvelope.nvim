//! The modules `nvl.*`, which exist only while `nvl` runs the code: `nvl.types` in a build
//! script, and `nvl.test` in a spec. No project has a file of them. Code that also runs
//! without `nvl` gets a virtual module instead.

pub struct Builtin {
    pub name: &'static str,
    /// Its code, with the annotations that a check reads.
    pub source: &'static str,
    /// The name that stands for its path.
    pub path: &'static str,
    /// The only place where it exists.
    pub place: &'static str,
    /// The library that a project must name to get it.
    pub lib: Option<&'static str>,
}

pub const TYPES: Builtin = Builtin {
    name: "nvl.types",
    source: include_str!("../lua/nvl/types.lua"),
    path: "<nvl.types>",
    place: "a build script",
    lib: None,
};

const fn of_test(name: &'static str, path: &'static str, source: &'static str) -> Builtin {
    Builtin { name, source, path, place: "a spec", lib: None }
}

/// `nvl.test`, the modules that it is made of, and what the hosts add to it.
pub const TEST: [Builtin; 7] = [
    of_test("nvl.test", "<nvl.test>", include_str!("../lua/nvl/test/init.lua")),
    of_test("nvl.test.assert", "<nvl.test.assert>", include_str!("../lua/nvl/test/assert.lua")),
    of_test("nvl.test.coverage", "<nvl.test.coverage>", include_str!("../lua/nvl/test/coverage.lua")),
    of_test("nvl.test.inspect", "<nvl.test.inspect>", include_str!("../lua/nvl/test/inspect.lua")),
    of_test("nvl.test.suite", "<nvl.test.suite>", include_str!("../lua/nvl/test/suite.lua")),
    of_test("nvl.test.worker", "<nvl.test.worker>", include_str!("../lua/nvl/test/worker.lua")),
    Builtin {
        lib: Some("neovim"),
        ..of_test("nvl.test.neovim", "<nvl.test.neovim>", include_str!("../lua/nvl/test/neovim.lua"))
    },
];

pub fn all() -> impl Iterator<Item = Builtin> {
    std::iter::once(TYPES).chain(TEST)
}

impl Builtin {
    /// Whether a project with the libraries `libs` has it.
    pub fn is_for(&self, libs: &[String]) -> bool {
        self.lib.is_none_or(|lib| libs.iter().any(|name| name == lib))
    }
}

pub fn named(module: &str) -> Option<Builtin> {
    all().find(|builtin| builtin.name == module)
}
