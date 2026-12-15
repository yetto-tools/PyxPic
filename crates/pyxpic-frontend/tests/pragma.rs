use pyxpic_frontend::{analyze_in, declared_device_in, pragma, Diagnostics, Language, TargetProfile};

const PY: &str = "#pragma device 16F887\n#pragma config WDT = OFF, LVP=OFF  # comentario\n\ndef main() -> None:\n    pass\n";
const BAS: &str = "#pragma device PIC16F887\n#pragma config WDT = OFF ' comentario\n#pragma config LVP = OFF // otro\nDO\nLOOP\n";

#[test]
fn pragma_device_y_config_en_python_y_basic() {
    for (lang, src) in [(Language::Python, PY), (Language::Basic, BAS)] {
        assert_eq!(declared_device_in(lang, src).as_deref(), Some("PIC16F887"));
        let res = analyze_in(lang, src, &TargetProfile::generic());
        assert!(!res.diagnostics.has_errors(), "{}", res.diagnostics.render(src, "x"));
        assert_eq!(res.program.unwrap().device.as_deref(), Some("PIC16F887"));
        let config = pragma::scan(src, &mut Diagnostics::default()).config;
        assert_eq!(config, [("WDT".to_string(), "OFF".to_string()), ("LVP".to_string(), "OFF".to_string())]);
    }
}

#[test]
fn pragma_contradictorio_es_error() {
    for src in [
        "#pragma config WDT = ON\n#pragma config WDT = OFF\n",
        "#pragma config WDT\n",
        "#pragma device 16F887\n#pragma device 16F628A\n",
        "#pragma device 16F628A\nfrom pyxpic.device import PIC16F887\n",
    ] {
        assert!(analyze_in(Language::Python, src, &TargetProfile::generic()).diagnostics.has_errors(), "{src}");
    }
}
