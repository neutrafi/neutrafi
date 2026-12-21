//! Links the Visual C++ runtime into the DLL: `audiodg.exe` may not find
//! `vcruntime140.dll`. The Universal CRT is part of Windows and stays dynamic.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    static_vcruntime::metabuild();
}
