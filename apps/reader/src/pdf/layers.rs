//! Which of a PDF's layers are on as it opens (M10 T10.6; ADR-037, 7).
//!
//! The PDF library does not draw what stands in a layer that is off, but it does not follow every
//! rule of the format about which are. So each question is answered twice, as the library does and
//! as the format says, and a file for which the two differ is refused.

use super::frame::File;
use super::tokens::{Dict, Id, Value, damaged};
use super::unreadable;
use crate::{Read, refused};
use delego_domain::reading::Why;
use std::cell::Cell;
use std::collections::HashSet;
use std::rc::Rc;

/// How deep the rule of a layer may go.
const MAX_DEPTH: usize = 32;

#[derive(Default)]
pub struct Layers {
    /// Off by the file's own lists of them, which is all the library knows.
    off: HashSet<Id>,
    /// On or off by what they are for: some are only seen in print.
    by_use: Vec<(Id, bool)>,
    /// Those of which it depends on the person's program whether they are.
    unsure: HashSet<Id>,
    /// All that the file lists as its layers.
    listed: HashSet<Id>,
    /// Whether a layer is off as long as nothing is said of it.
    is_off_first: bool,
    /// How many layers and rules may still be looked at. Those that name the same ones over and
    /// over are very many from a small file.
    left: Cell<usize>,
}

const MAX_STEPS: usize = 5_000_000;

impl Layers {
    pub fn of(file: &File, catalog: &Dict) -> Read<Layers> {
        let mut layers = Layers {
            left: Cell::new(MAX_STEPS),
            ..Layers::default()
        };
        let Some(properties) = file.get(catalog, "OCProperties")?.dict().cloned() else {
            return Ok(layers);
        };
        let Some(config) = file.get(&properties, "D")?.dict().cloned() else {
            return Ok(layers);
        };
        let listed = |dict: &Dict, name: &str| Ok(links(&file.get(dict, name)?));
        layers.listed.extend(listed(&properties, "OCGs")?);
        match file.get(&config, "BaseState")?.name() {
            None | Some(b"ON" | b"Unchanged") => {}
            Some(b"OFF") => {
                layers.is_off_first = true;
                layers.off.extend(layers.listed.iter().copied());
            }
            Some(_) => return Err(damaged()),
        }
        for id in listed(&config, "ON")? {
            layers.off.remove(&id);
        }
        for id in listed(&config, "OFF")? {
            layers.off.insert(id);
            if !layers.listed.contains(&id) {
                // Some programs only follow what is said of those the file lists.
                layers.unsure.insert(id);
            }
        }
        let rules = file.get(&config, "AS")?;
        for rule in rules.list().unwrap_or_default() {
            let rule = file.at(rule)?.dict().ok_or_else(damaged)?.clone();
            if file.get(&rule, "Event")?.name() == Some(b"View") {
                let kinds = file.get(&rule, "Category")?;
                for id in listed(&rule, "OCGs")? {
                    layers.follow(file, id, kinds.list().unwrap_or_default())?;
                }
            }
        }
        Ok(layers)
    }

    /// Whether a layer is on because of what it is for, as far as these kinds of use go.
    fn follow(&mut self, file: &File, id: Id, kinds: &[Value]) -> Read<()> {
        let layer = file
            .at(&Value::Link(id))?
            .dict()
            .ok_or_else(damaged)?
            .clone();
        let Some(uses) = file.get(&layer, "Usage")?.dict().cloned() else {
            return Ok(());
        };
        for kind in kinds {
            let kind = file.at(kind)?;
            let (name, state) = match kind.name().ok_or_else(damaged)? {
                b"View" => ("View", "ViewState"),
                b"Print" => ("Print", "PrintState"),
                b"Export" => ("Export", "ExportState"),
                b"CreatorInfo" | b"PageElement" => continue,
                // How near one looks, who it is, and in which language.
                _ => {
                    self.unsure.insert(id);
                    continue;
                }
            };
            let Some(own) = file.get(&uses, name)?.dict().cloned() else {
                continue;
            };
            match file.get(&own, state)?.name() {
                Some(b"ON") => self.by_use.push((id, true)),
                Some(b"OFF") => self.by_use.push((id, false)),
                None => {}
                Some(_) => return Err(damaged()),
            }
        }
        Ok(())
    }

    /// Whether what these properties name is on. `is_a_layer` says that the format takes them for
    /// a layer here; the library does so whenever the file has them as an object.
    pub fn is_on(&self, file: &File, properties: &Value, is_a_layer: bool) -> Read<bool> {
        let dict = file.at(properties)?;
        let dict = dict.dict();
        if is_a_layer && dict.is_none() {
            return Err(damaged());
        }
        let dict = dict.cloned().unwrap_or_default();
        let own = match properties {
            Value::Link(id) => Some(*id),
            _ => None,
        };
        let is_of_layers = file.get(&dict, "Type")?.name() == Some(b"OCMD");
        let by_library = match own {
            _ if is_of_layers => {
                self.by_its_layers(file, &dict, |id| Ok(!self.off.contains(&id)))?
            }
            Some(id) => !self.off.contains(&id),
            None => true,
        };
        let is_so = match own {
            _ if !is_a_layer => true,
            _ if is_of_layers => match file.get(&dict, "VE")? {
                Value::Nothing => self.by_its_layers(file, &dict, |id| self.is_layer_on(id))?,
                rule => self.by_rule(file, &rule, 0)?,
            },
            Some(id) => self.is_layer_on(id)?,
            None => return Err(damaged()),
        };
        match is_so == by_library {
            true => Ok(is_so),
            false => Err(unreadable()),
        }
    }

    fn spend(&self) -> Read<()> {
        let left = self.left.get().checked_sub(1);
        self.left.set(left.ok_or(refused(Why::TooLarge))?);
        Ok(())
    }

    fn is_layer_on(&self, id: Id) -> Read<bool> {
        self.spend()?;
        if self.unsure.contains(&id) || self.is_off_first && !self.listed.contains(&id) {
            return Err(unreadable());
        }
        let mut uses = self.by_use.iter().filter(|(own, _)| *own == id);
        let first = uses.next().map(|(_, is_on)| *is_on);
        Ok(match first {
            // One use that turns it off is enough.
            Some(is_on) => is_on && uses.all(|(_, is_on)| *is_on),
            None => !self.off.contains(&id),
        })
    }

    /// Whether what stands in several layers is on.
    fn by_its_layers(
        &self,
        file: &File,
        dict: &Dict,
        is_on: impl Fn(Id) -> Read<bool>,
    ) -> Read<bool> {
        let layers = match dict.get(b"OCGs") {
            Value::Link(id) => match file.get(dict, "OCGs")? {
                Value::List(list) => links(&Value::List(list)),
                _ => vec![*id],
            },
            layers => links(layers),
        };
        let layers = layers.into_iter().map(is_on).collect::<Read<Vec<_>>>()?;
        if layers.is_empty() {
            return Ok(true);
        }
        let mut layers = layers.into_iter();
        Ok(match file.get(dict, "P")?.name() {
            None | Some(b"AnyOn") => layers.any(|is_on| is_on),
            Some(b"AllOn") => layers.all(|is_on| is_on),
            Some(b"AnyOff") => layers.any(|is_on| !is_on),
            Some(b"AllOff") => layers.all(|is_on| !is_on),
            Some(_) => return Err(damaged()),
        })
    }

    /// Whether something is on by a rule over layers: `[/And 1 0 R [/Not 2 0 R]]`.
    fn by_rule(&self, file: &File, rule: &Value, depth: usize) -> Read<bool> {
        self.spend()?;
        if depth > MAX_DEPTH {
            return Err(damaged());
        }
        let value = file.at(rule)?;
        let Some(list) = value.list() else {
            let Value::Link(id) = rule else {
                return Err(damaged());
            };
            return self.is_layer_on(*id);
        };
        let (kind, parts) = list.split_first().ok_or_else(damaged)?;
        let parts = parts.iter().map(|part| self.by_rule(file, part, depth + 1));
        let parts = parts.collect::<Read<Vec<_>>>()?;
        match (kind.name(), parts.as_slice()) {
            (Some(b"And"), [_, ..]) => Ok(parts.iter().all(|is_on| *is_on)),
            (Some(b"Or"), [_, ..]) => Ok(parts.iter().any(|is_on| *is_on)),
            (Some(b"Not"), [is_on]) => Ok(!is_on),
            _ => Err(damaged()),
        }
    }
}

/// The objects a list names.
fn links(list: &Value) -> Vec<Id> {
    let list = list.list().unwrap_or_default().iter();
    list.filter_map(|value| match value {
        Value::Link(id) => Some(*id),
        _ => None,
    })
    .collect()
}

/// What a page has under these names, or nothing.
pub fn part_of(file: &File, resources: &Dict, kind: &str) -> Read<Rc<Dict>> {
    Ok(file
        .get(resources, kind)?
        .dict()
        .cloned()
        .unwrap_or_default())
}
