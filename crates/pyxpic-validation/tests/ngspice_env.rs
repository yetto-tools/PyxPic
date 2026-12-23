//! Dónde busca ngspice el adaptador. En su propio archivo (proceso) porque cambia el entorno.
use pyxpic_validation::ngspice::default_exe;

#[test]
fn ngspice_is_looked_up_in_the_variable_then_the_user_install_then_the_path() {
    let base = std::env::temp_dir().join(format!("pyxpic-ngenv-{}", std::process::id()));
    let bin = base.join("Programs/ngspice/Spice64/bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::env::remove_var("NGSPICE");
    std::env::set_var("LOCALAPPDATA", &base);
    // sin el ejecutable en la carpeta de usuario: el del PATH
    assert_eq!(default_exe(), "ngspice");
    // con él: ese
    let exe = bin.join("ngspice_con.exe");
    std::fs::write(&exe, b"").unwrap();
    assert_eq!(std::path::PathBuf::from(default_exe()), exe);
    // la variable manda sobre todo
    std::env::set_var("NGSPICE", "/otra/ruta/ngspice");
    assert_eq!(default_exe(), "/otra/ruta/ngspice");
}
