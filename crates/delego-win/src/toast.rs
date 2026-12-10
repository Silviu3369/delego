//! Windows notifications (M7 T7.12), through the Windows Runtime's `ToastNotificationManager`
//! (learn.microsoft.com, Windows.UI.Notifications).
//!
//! What a notification says is decided before it gets here (`delego_client::notices`); this
//! module only shows two lines of plain text. The text goes into the notification's XML as text
//! nodes, through the XML document's own calls, never as markup, so no text can add an image, a
//! link, a button or a sound.
//!
//! A desktop app shows a notification only when its Start menu shortcut carries its
//! AppUserModelID (learn.microsoft.com, "How to enable desktop toast notifications through an
//! AppUserModelID"); Delego's installer puts the app's identifier on it. A development build has
//! no such shortcut: Windows then shows nothing, or refuses, and the caller says so.
//!
//! Clicking it calls `on_click` while the desktop runs (`ToastNotification.Activated`: "Apps
//! that are running subscribe to this event"); the caller keeps the [`Toast`] while the thing it
//! is about waits, so its handler stays alive.

use windows::Data::Xml::Dom::XmlDocument;
use windows::Foundation::TypedEventHandler;
use windows::UI::Notifications::{ToastNotification, ToastNotificationManager, ToastTemplateType};
use windows::core::{HSTRING, IInspectable};

/// A notification Windows was asked to show; dropping it drops its click handler.
pub struct Toast(#[allow(dead_code)] ToastNotification);

/// The two lines of a notification: the first in bold.
fn content(title: &str, body: &str) -> windows::core::Result<XmlDocument> {
    // ToastText02: one line of bold text, then regular text wrapped over the next two.
    let content = ToastNotificationManager::GetTemplateContent(ToastTemplateType::ToastText02)?;
    let lines = content.GetElementsByTagName(&HSTRING::from("text"))?;
    for (index, text) in [title, body].into_iter().enumerate() {
        let line = lines.Item(index as u32)?;
        line.AppendChild(&content.CreateTextNode(&HSTRING::from(text))?)?;
    }
    Ok(content)
}

/// Shows a notification as the app `app_id`, under `group` and `tag` (at most 64 characters
/// each, learn.microsoft.com, ToastNotification.Tag), so it can be withdrawn.
pub fn show_toast(
    app_id: &str,
    group: &str,
    tag: &str,
    title: &str,
    body: &str,
    on_click: Box<dyn Fn() + Send + Sync + 'static>,
) -> Result<Toast, String> {
    let shown = || -> windows::core::Result<Toast> {
        let toast = ToastNotification::CreateToastNotification(&content(title, body)?)?;
        toast.SetTag(&HSTRING::from(tag))?;
        toast.SetGroup(&HSTRING::from(group))?;
        toast.Activated(&TypedEventHandler::<ToastNotification, IInspectable>::new(
            move |_, _| {
                on_click();
                Ok(())
            },
        ))?;
        ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(app_id))?
            .Show(&toast)?;
        Ok(Toast(toast))
    };
    shown().map_err(|error| error.message())
}

/// Removes the notification `group`/`tag` of `app_id` from the screen and the notification
/// centre, if it is still there.
pub fn withdraw_toast(app_id: &str, group: &str, tag: &str) -> Result<(), String> {
    ToastNotificationManager::History()
        .and_then(|history| {
            history.RemoveGroupedTagWithId(
                &HSTRING::from(tag),
                &HSTRING::from(group),
                &HSTRING::from(app_id),
            )
        })
        .map_err(|error| error.message())
}

/// Removes every notification of `app_id` in `group` whose tag is not in `keep`; the number
/// removed. Windows keeps a desktop app's notifications in its notification centre after the
/// app ends, so a desktop that quit or crashed leaves them there.
pub fn withdraw_toasts_except(app_id: &str, group: &str, keep: &[String]) -> Result<usize, String> {
    let removed = || -> windows::core::Result<usize> {
        let history = ToastNotificationManager::History()?;
        let app = HSTRING::from(app_id);
        let ours = HSTRING::from(group);
        let shown = history.GetHistoryWithId(&app)?;
        let mut stale = Vec::new();
        for index in 0..shown.Size()? {
            let toast = shown.GetAt(index)?;
            let tag = toast.Tag()?;
            let text = tag.to_string();
            if toast.Group()? == ours && !keep.contains(&text) {
                stale.push(tag);
            }
        }
        for tag in &stale {
            history.RemoveGroupedTagWithId(tag, &ours, &app)?;
        }
        Ok(stale.len())
    };
    removed().map_err(|error| error.message())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn t712_a_notifications_text_is_text_and_never_markup() {
        let title = "An approval waits for you";
        let body =
            "<image src=\"https://example.test/x.png\"/><action content=\"Approve\"/> & more";
        let document = content(title, body).expect("content");
        let xml = document.GetXml().expect("xml").to_string();
        assert!(xml.contains("An approval waits for you"));
        assert!(
            xml.contains("&lt;image src="),
            "the body is escaped text: {xml}"
        );
        assert!(xml.contains("&amp; more"));
        assert_eq!(
            document
                .GetElementsByTagName(&HSTRING::from("image"))
                .expect("images")
                .Length()
                .expect("length"),
            0
        );
        assert_eq!(
            document
                .GetElementsByTagName(&HSTRING::from("action"))
                .expect("actions")
                .Length()
                .expect("length"),
            0
        );
        let lines = document
            .GetElementsByTagName(&HSTRING::from("text"))
            .expect("lines");
        assert_eq!(lines.Length().expect("length"), 2);
        assert_eq!(
            lines
                .Item(1)
                .expect("body")
                .InnerText()
                .expect("text")
                .to_string(),
            body
        );
    }
}
