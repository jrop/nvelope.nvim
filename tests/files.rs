use nvelope::files::{TemporaryFolder, own_lua, write};
use std::sync::Barrier;

/// Every round, each writer writes a file into a folder that none has made yet, at a time that
/// all of them agree on, so they make it together.
#[test]
fn write_makes_the_same_folders_as_other_writers_at_the_same_time() {
    const WRITERS: usize = 4;
    let folder = TemporaryFolder::new().unwrap();
    let barrier = Barrier::new(WRITERS);
    std::thread::scope(|scope| {
        for id in 0..WRITERS {
            let (folder, barrier) = (&folder, &barrier);
            scope.spawn(move || {
                for round in 0..100 {
                    barrier.wait();
                    let path = folder.0.join(format!("{round}/a/b/c/{id}"));
                    write(&path, id.to_string().as_bytes()).unwrap();
                }
            });
        }
    });
    assert!((0..WRITERS).all(|id| folder.0.join(format!("99/a/b/c/{id}")).is_file()));
}

#[test]
fn own_lua_leaves_out_the_folders_that_other_tools_fill() {
    let folder = TemporaryFolder::new().unwrap();
    let own = ["build/a.lua", "lua/my/target/init.lua", "lua/my/venv.lua", "spec/a_spec.lua", "target.lua"];
    let others = [
        ".venv/a.lua",
        "crates/one/target/debug/a.lua",
        "dist/a.lua",
        "lua/my/vendor/dep.lua",
        "lua_modules/share/a.lua",
        "node_modules/a/b.lua",
        "target/debug/a.lua",
        "venv/lib/a.lua",
    ];
    for path in own.iter().chain(&others) {
        write(&folder.0.join(path), b"return 1\n").unwrap();
    }
    assert_eq!(own_lua(&folder.0).unwrap(), own);
}
