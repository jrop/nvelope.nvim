pub mod build;
pub mod builtin;
pub mod bundle;
pub mod check;
pub mod deps;
pub mod download;
pub mod files;
pub mod fmt;
pub mod git;
pub mod glob;
pub mod interpreter;
pub mod literal;
pub mod lsp;
pub mod manifest;
pub mod number;
pub mod nvim;
pub mod parser;
pub mod plugins;
pub mod process;
pub mod publish;
pub mod registry;
pub mod scaffold;
pub mod scripts;
pub mod self_update;
pub mod test;
pub mod transform;
pub mod types;
pub mod virtual_module;

/// The version of the release that this copy came from. The release job sets it, so a build
/// of a checkout has none.
pub const RELEASE: Option<&str> = option_env!("NVL_RELEASE");

/// The version that this copy reports.
pub const VERSION: &str = match RELEASE {
    Some(version) => version,
    None => env!("CARGO_PKG_VERSION"),
};

/// What a command reports when it cannot go on, as one line for a person.
#[derive(Debug)]
pub struct Error(pub String);

pub type Result<T> = std::result::Result<T, Error>;

/// Ends the function with an `Error`, from the arguments of `format!`.
#[macro_export]
macro_rules! bail {
    ($($argument:tt)*) => { return Err($crate::Error(format!($($argument)*))) };
}

/// What `run` makes of each item, on every core. The first item that fails decides the
/// error, whichever thread fails first.
pub fn in_parallel<T: Sync, R: Send>(items: &[T], run: impl Fn(&T) -> Result<R> + Sync + Send) -> Result<Vec<R>> {
    use rayon::prelude::*;
    items.par_iter().map(run).collect::<Vec<_>>().into_iter().collect()
}
