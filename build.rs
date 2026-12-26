use std::path::{Path, PathBuf};
use std::{env, fs};

fn main() {
    println!("cargo::rerun-if-changed=database/migrations");
    println!("cargo::rerun-if-changed=database/schema");

    write_migration_names();
}

/// The names of Layer8's migrations, which tell a backup of its database from a newer one or another's. There
/// are none without the folder, as when Docker builds the dependencies alone.
fn write_migration_names() {
    let folder = Path::new("database/migrations");
    let mut names: Vec<String> = if folder.exists() {
        fs::read_dir(folder)
            .expect("the migrations can be listed")
            .filter_map(|entry| {
                let path = entry.ok()?.path();

                (path.extension()? == "rs").then(|| path.file_stem()?.to_str().map(str::to_owned))?
            })
            .collect()
    } else {
        Vec::new()
    };
    names.sort();

    let target = PathBuf::from(env::var("OUT_DIR").expect("cargo names OUT_DIR")).join("migrations.rs");
    fs::write(target, format!("&{names:?}")).expect("the names can be written");
}
