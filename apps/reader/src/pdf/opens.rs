//! What a file does by itself as it opens (M10 T10.6; ADR-037, 7 and 8). A script may write into
//! its fields, show what is hidden or hide what is shown. Nothing of it is run here, so nobody
//! knows what a person sees of such a file, and it is refused. Going to a page, or asking whether
//! to print it, changes nothing.

use super::frame::File;
use super::tokens::{Dict, Value, damaged};
use super::unreadable;
use crate::{Read, refused};
use delego_domain::reading::Why;

/// The most actions and names that are looked at for one place of the file.
const MAX_STEPS: usize = 10_000;

/// Refuses a file that changes itself as it opens.
pub fn file_is_quiet(file: &File, catalog: &Dict) -> Read<()> {
    is_action_quiet(file, &file.get(catalog, "OpenAction")?)?;
    let names = super::layers::part_of(file, catalog, "Names")?;
    // A tree of names, each with its script.
    let mut to_see = vec![file.get(&names, "JavaScript")?];
    let mut steps = MAX_STEPS;
    while let Some(node) = to_see.pop() {
        let Some(node) = node.dict() else {
            continue;
        };
        let scripts = file.get(node, "Names")?;
        for script in scripts.list().unwrap_or_default().iter().skip(1).step_by(2) {
            is_action_quiet(file, &file.at(script)?)?;
        }
        let kids = file.get(node, "Kids")?;
        for kid in kids.list().unwrap_or_default() {
            steps = steps.checked_sub(1).ok_or(refused(Why::TooLarge))?;
            to_see.push(file.at(kid)?);
        }
    }
    Ok(())
}

/// The same for what a page or a field does on these occasions.
pub fn is_quiet(file: &File, actions: &Value, occasions: &[&str]) -> Read<()> {
    let Some(actions) = actions.dict() else {
        return Ok(());
    };
    for occasion in occasions {
        is_action_quiet(file, &file.get(actions, occasion)?)?;
    }
    Ok(())
}

/// Refuses a field whose looks a script may change. One that only says how its number or date is
/// written has it drawn that way, and programs show the drawing. Those of a choice they draw anew.
pub fn is_only_a_format(file: &File, actions: &Value, is_a_choice: bool) -> Read<()> {
    let Some(actions) = actions.dict() else {
        return Ok(());
    };
    let format = file.get(actions, "F")?;
    let is_one = match format.dict() {
        None => format.is_nothing(),
        Some(action) => {
            !is_a_choice
                && file.get(action, "Next")?.is_nothing()
                && file.get(action, "S")?.name() == Some(b"JavaScript")
                && is_a_format(&script_of(file, action)?)
        }
    };
    match is_one {
        true => Ok(()),
        false => Err(unreadable()),
    }
}

/// An action, and all that follow it.
fn is_action_quiet(file: &File, action: &Value) -> Read<()> {
    let mut to_see = vec![action.clone()];
    let mut steps = MAX_STEPS;
    while let Some(action) = to_see.pop() {
        // Anything else is a place in the file to go to, or nothing.
        let Some(action) = action.dict() else {
            continue;
        };
        steps = steps.checked_sub(1).ok_or(refused(Why::TooLarge))?;
        let kind = file.get(action, "S")?;
        let is_quiet = match kind.name() {
            None => !file.get(action, "D")?.is_nothing(),
            Some(b"JavaScript") => is_plain(&script_of(file, action)?),
            // One that goes to a page of another file shows that in the place of this one.
            Some(kind) => matches!(
                kind,
                b"GoTo" | b"Launch" | b"Thread" | b"URI" | b"Named" | b"Trans"
            ),
        };
        if !is_quiet {
            return Err(unreadable());
        }
        match file.get(action, "Next")? {
            Value::List(next) => {
                for next in next.iter() {
                    to_see.push(file.at(next)?);
                }
            }
            next => to_see.push(next),
        }
    }
    Ok(())
}

/// The script of an action. In either of the two ways a text is written: a byte or two for a
/// letter.
fn script_of(file: &File, action: &Dict) -> Read<String> {
    let bytes = match file.get(action, "JS")? {
        Value::Text(text) => text.to_vec(),
        Value::Stream(script) => file.data(&script)?.to_vec(),
        _ => return Err(damaged()),
    };
    Ok(text_of(&bytes))
}

/// A text of the file that is not drawn. What it says in letters of its own list is not told apart.
pub fn text_of(bytes: &[u8]) -> String {
    let Some(units) = bytes.strip_prefix(b"\xFE\xFF") else {
        return bytes.iter().map(|byte| char::from(*byte)).collect();
    };
    let units = units.chunks(2).map(|two| {
        let number = |nth: usize| u16::from(two.get(nth).copied().unwrap_or(0));
        number(0) << 8 | number(1)
    });
    char::decode_utf16(units)
        .map(|letter| letter.unwrap_or(char::REPLACEMENT_CHARACTER))
        .collect()
}

/// Whether a script does one thing that changes nothing of the page: it asks to print, or tells
/// something beside it.
fn is_plain(script: &str) -> bool {
    match call_of(script) {
        None => script.trim().trim_end_matches(';').trim_end().is_empty(),
        Some(name) => matches!(name, "print" | "app.alert"),
    }
}

/// Whether a script only says how a field's number or date is written, by one of the calls that
/// programs for forms have for it.
fn is_a_format(script: &str) -> bool {
    let is_a_name = |name: &str| name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    call_of(script)
        .and_then(|name| name.strip_prefix("AF"))
        .is_some_and(|name| {
            is_a_name(name) && (name.ends_with("_Format") || name.ends_with("_FormatEx"))
        })
}

/// What a script calls, when it is one call with values that are written there.
fn call_of(script: &str) -> Option<&str> {
    let script = script.trim().trim_end_matches(';').trim_end();
    let script = script.strip_prefix("this.").unwrap_or(script);
    let (name, rest) = script.split_once('(')?;
    let is_a_value = |c: char| c.is_alphanumeric() || " \t\r\n,:.{}\"'-/%$€£\\_".contains(c);
    let values = rest.strip_suffix(')')?;
    values.chars().all(is_a_value).then_some(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_script_is_plain_when_it_does_one_thing_that_changes_nothing() {
        for script in [
            "",
            " ;",
            "print()",
            "this.print({bUI: true, bSilent: false, bShrinkToFit: true});",
            "app.alert('Print two copies.');",
        ] {
            assert!(is_plain(script), "{script}");
            assert!(!is_a_format(script), "{script}");
        }
        for script in [
            "AFNumber_Format(2, 0, 0, 0, \"\\u20AC \", true);",
            "AFDate_FormatEx(\"dd/mm/yyyy\");\r\n",
        ] {
            assert!(is_a_format(script), "{script}");
            assert!(!is_plain(script), "{script}");
        }
        for script in [
            "x = 1",
            "print",
            "print(f())",
            "print(); x()",
            "print(x = 1)",
            "f.print()",
            "app.launchURL(1)",
            "app.alert(this.dirty = 1)",
            "AFNumber_Keystroke(2, 0, 0, 0, \"\", true)",
            "x AF_Format()",
            "AF[x]_Format(1)",
        ] {
            assert!(!is_plain(script) && !is_a_format(script), "{script}");
        }
    }
}
