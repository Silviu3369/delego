//! Word and Excel files (ADR-037, 12): an archive of XML parts, unpacked in memory. Only the parts
//! named in ADR-037 (6) are opened, nothing is followed out of the archive, and no part of it is
//! ever written anywhere.

mod excel;
mod names;
mod package;
mod theme;
mod word;
mod xml;

use crate::gathered::Gathered;
use crate::{Read, refused};
use delego_domain::reading::{Format, LeftOut, Why, said};
use package::{Link, Package};

pub fn read(format: Format, file: &[u8]) -> Read<said::Reading> {
    let mut package = Package::open(file)?;
    let main = package.main_part(format)?;
    match format {
        Format::Excel => excel::read(&mut package, &main),
        Format::Word => word::read(&mut package, &main),
        Format::Pdf => Err(refused(Why::NotItsFormat)),
    }
}

/// Counts the files a part holds inside it, from its relationships. None is ever opened.
fn leave_out_files(links: &[Link], gathered: &mut Gathered) {
    let is_a_file = |link: &&Link| {
        let kinds = ["oleObject", "package", "aFChunk"];
        link.part.is_some() && kinds.contains(&link.kind.as_str())
    };
    gathered.leave_out(
        LeftOut::EmbeddedFile,
        links.iter().filter(is_a_file).count(),
    );
}
