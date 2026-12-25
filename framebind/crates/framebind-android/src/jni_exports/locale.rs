//! The system's locale, read through JNI for the app's text.

use jni::objects::JString;
use jni::{Env, jni_sig, jni_str};

/// The default locale as a BCP 47 tag (`Locale.getDefault().toLanguageTag()`, such as
/// "ja-JP" or "zh-Hant-TW"), as Java gives it: the font chain checks it with
/// `system_fonts::is_usable_locale_tag` and `Env::locale` with `Locale::parse`
/// (`host::values::locale`). A Java exception is cleared and counts as unknown.
pub(super) fn system_locale(env: &mut Env<'_>) -> Option<String> {
    fn tag(env: &mut Env<'_>) -> jni::errors::Result<String> {
        let locale = env
            .call_static_method(
                jni_str!("java/util/Locale"),
                jni_str!("getDefault"),
                jni_sig!("()Ljava/util/Locale;"),
                &[],
            )?
            .l()?;
        let lang = env
            .call_method(
                &locale,
                jni_str!("toLanguageTag"),
                jni_sig!("()Ljava/lang/String;"),
                &[],
            )?
            .l()?;
        env.cast_local::<JString>(lang)?.try_to_string(env)
    }
    let lang = tag(env);
    if env.exception_check() {
        env.exception_clear();
    }
    lang.ok()
}
