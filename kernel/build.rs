use std::{env, fmt::Write, fs, path::Path};

fn main() {
    let dir = env::var("CARGO_MANIFEST_DIR").unwrap();
    let script = Path::new(&dir).join("link.ld");
    println!("cargo:rustc-link-arg-bins=-T{}", script.display());
    println!("cargo:rerun-if-changed=link.ld");
    println!("cargo:rerun-if-changed=src/arch/start.S");

    // The programs the Makefile built, for init to put in /bin.
    let bin = Path::new(&dir).join("../build/bin");
    println!("cargo:rerun-if-changed={}", bin.display());
    let mut names: Vec<_> = fs::read_dir(&bin)
        .expect("build/bin: run make, which builds userland first")
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    let mut table = String::from("static PROGRAMS: &[(&str, &[u8])] = &[\n");
    for name in names {
        let path = bin.join(&name).canonicalize().unwrap();
        println!("cargo:rerun-if-changed={}", path.display());
        writeln!(table, "    ({name:?}, include_bytes!({path:?})),").unwrap();
    }
    table += "];\n";
    fs::write(Path::new(&env::var("OUT_DIR").unwrap()).join("programs.rs"), table).unwrap();
}
