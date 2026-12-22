//! The desktop's colour scheme on Linux: the desktop portal's
//! `color-scheme` setting, which KDE, GNOME and the rest all answer, read
//! at the start and followed as it changes. winit and damascene's native
//! host know neither.
//!
//! `DAMASCENE_COLOR_SCHEME=dark` or `light`, damascene's own way to force
//! one, is kept to and the desktop not asked.

use std::sync::mpsc;
use std::time::Duration;

use damascene_core::ColorScheme;
use zbus::blocking::{Connection, Proxy};
use zbus::zvariant::{OwnedValue, Value};

use super::{Desk, Said};

const NAMESPACE: &str = "org.freedesktop.appearance";
const KEY: &str = "color-scheme";

/// How long the window waits for the first answer, so as not to open light
/// on a dark desktop. A portal still starting is not waited for: its
/// answer is followed when it comes.
const PATIENCE: Duration = Duration::from_millis(300);

/// The scheme now, when the desktop says within [`PATIENCE`]; it and each
/// change are said to `desk`.
pub fn follow(desk: Desk) -> Option<ColorScheme> {
    match std::env::var("DAMASCENE_COLOR_SCHEME").unwrap_or_default().trim().to_ascii_lowercase().as_str() {
        "dark" => return Some(ColorScheme::Dark),
        "light" => return Some(ColorScheme::Light),
        _ => {}
    }
    let (first, answer) = mpsc::channel();
    std::thread::spawn(move || {
        // No portal, or no session bus: the app stays light.
        let _ = watch(|scheme| {
            // Said both ways: the window may have just stopped waiting.
            let _ = first.send(scheme);
            desk.say(Said::Scheme(scheme));
        });
    });
    answer.recv_timeout(PATIENCE).ok().flatten()
}

/// Says the scheme to `heard`, now and at every change, until the portal
/// is gone.
fn watch(heard: impl Fn(Option<ColorScheme>)) -> zbus::Result<()> {
    let bus = Connection::session()?;
    let settings = Proxy::new(&bus, "org.freedesktop.portal.Desktop", "/org/freedesktop/portal/desktop", "org.freedesktop.portal.Settings")?;
    // Listening starts before the first answer: no change falls between.
    let changes = settings.receive_signal("SettingChanged")?;
    // `Read` is the older of the portal's two calls and answers on every
    // version, with the value in a variant of its own.
    // A portal without the setting has no preference to wait for.
    heard(settings.call::<_, _, OwnedValue>("Read", &(NAMESPACE, KEY)).ok().and_then(|value| scheme(&value)));
    for change in changes {
        let body = change.body();
        if let Ok((namespace, key, value)) = body.deserialize::<(&str, &str, Value)>()
            && (namespace, key) == (NAMESPACE, KEY)
        {
            heard(scheme(&value));
        }
    }
    Ok(())
}

/// The setting's value as a scheme: 1 is dark, 2 light, and 0 no
/// preference.
fn scheme(value: &Value) -> Option<ColorScheme> {
    match value {
        Value::Value(inner) => scheme(inner),
        Value::U32(1) => Some(ColorScheme::Dark),
        Value::U32(2) => Some(ColorScheme::Light),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_portals_value_is_read_bare_or_in_variants() {
        let boxed = |value: u32| Value::Value(Box::new(Value::Value(Box::new(Value::U32(value)))));
        assert_eq!(scheme(&Value::U32(1)), Some(ColorScheme::Dark));
        assert_eq!(scheme(&boxed(1)), Some(ColorScheme::Dark));
        assert_eq!(scheme(&boxed(2)), Some(ColorScheme::Light));
        assert_eq!(scheme(&boxed(0)), None);
        assert_eq!(scheme(&Value::Str("dark".into())), None);
    }
}
