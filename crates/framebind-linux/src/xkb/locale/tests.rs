//! Which variable names the locale.

use super::*;

fn locale(set: &[(&str, &str)]) -> String {
    let variable = |name: &str| {
        let found = set.iter().find(|(set, _)| *set == name);
        found.map(|(_, value)| OsString::from(value))
    };
    let locale = compose_locale(variable);
    locale.into_string().expect("the tests' names are UTF-8")
}

#[test]
fn the_first_variable_set_names_it() {
    let lang = ("LANG", "de_DE.UTF-8");
    let ctype = ("LC_CTYPE", "pt_BR.UTF-8");
    assert_eq!(locale(&[lang]), "de_DE.UTF-8");
    assert_eq!(locale(&[lang, ctype]), "pt_BR.UTF-8");
    let all = ("LC_ALL", "fr_FR.UTF-8");
    assert_eq!(locale(&[lang, ctype, all]), "fr_FR.UTF-8");
    assert_eq!(locale(&[lang, ("LC_ALL", "")]), "de_DE.UTF-8", "empty");
}

#[test]
fn no_usable_locale_is_the_c_locale() {
    assert_eq!(locale(&[]), "C");
    assert_eq!(locale(&[("LANG", "a\0b")]), "C");
    let long = "x".repeat(MAX_LOCALE_BYTES + 1);
    assert_eq!(locale(&[("LANG", &long)]), "C");
    let fits = "x".repeat(MAX_LOCALE_BYTES);
    assert_eq!(locale(&[("LANG", &fits)]), fits);
}
