//! Which vocabularies Word and Excel know. A part may hold one thing in two forms, and a program
//! shows the first whose vocabularies it knows, so what a person sees rests on these lists. Each
//! name in them was asked of Word 16 and Excel 16 (`docs/sources.md`).

/// The program whose file is read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Program {
    Word,
    Excel,
}

impl Program {
    /// Whether it knows the vocabulary of this name. `None` for one that looks like Office's own
    /// and was not asked for: a later program may know it, and show what an earlier one does not.
    pub fn knows(self, name: &str) -> Option<bool> {
        const OFFICE: [&str; 4] = [
            "http://schemas.openxmlformats.org/",
            "http://purl.oclc.org/ooxml/",
            "http://schemas.microsoft.com/",
            "urn:schemas-microsoft-com:",
        ];
        let (own, other) = match self {
            Program::Word => (ONLY_WORD, ONLY_EXCEL),
            Program::Excel => (ONLY_EXCEL, ONLY_WORD),
        };
        if BOTH.contains(&name) || own.contains(&name) {
            Some(true)
        } else if NEITHER.contains(&name) || other.contains(&name) && name != NOT_ASKED_OF_WORD {
            Some(false)
        } else if OFFICE.iter().any(|start| name.starts_with(start)) {
            None
        } else {
            Some(false)
        }
    }
}

/// Word opened no file with this one, for another reason.
const NOT_ASKED_OF_WORD: &str = "http://schemas.microsoft.com/office/word/2003/wordml";

/// Those both know.
const BOTH: &[&str] = &[
    "http://purl.oclc.org/ooxml/drawingml/chart",
    "http://purl.oclc.org/ooxml/drawingml/chartDrawing",
    "http://purl.oclc.org/ooxml/drawingml/diagram",
    "http://purl.oclc.org/ooxml/drawingml/lockedCanvas",
    "http://purl.oclc.org/ooxml/drawingml/main",
    "http://purl.oclc.org/ooxml/drawingml/picture",
    "http://purl.oclc.org/ooxml/drawingml/spreadsheetDrawing",
    "http://purl.oclc.org/ooxml/drawingml/wordprocessingDrawing",
    "http://purl.oclc.org/ooxml/officeDocument/bibliography",
    "http://purl.oclc.org/ooxml/officeDocument/customXml",
    "http://purl.oclc.org/ooxml/officeDocument/math",
    "http://purl.oclc.org/ooxml/officeDocument/relationships",
    "http://purl.oclc.org/ooxml/presentationml/main",
    "http://purl.oclc.org/ooxml/schemaLibrary/main",
    "http://purl.oclc.org/ooxml/spreadsheetml/main",
    "http://purl.oclc.org/ooxml/wordprocessingml/main",
    "http://schemas.microsoft.com/ink/2010/main",
    "http://schemas.microsoft.com/office/2006/activeX",
    "http://schemas.microsoft.com/office/2006/xmlPackage",
    "http://schemas.microsoft.com/office/2009/07/customui",
    "http://schemas.microsoft.com/office/2019/extlst",
    "http://schemas.microsoft.com/office/drawing/2007/8/2/chart",
    "http://schemas.microsoft.com/office/drawing/2008/diagram",
    "http://schemas.microsoft.com/office/drawing/2010/chartDrawing",
    "http://schemas.microsoft.com/office/drawing/2010/compatibility",
    "http://schemas.microsoft.com/office/drawing/2010/diagram",
    "http://schemas.microsoft.com/office/drawing/2010/main",
    "http://schemas.microsoft.com/office/drawing/2010/picture",
    "http://schemas.microsoft.com/office/drawing/2010/slicer",
    "http://schemas.microsoft.com/office/drawing/2012/chart",
    "http://schemas.microsoft.com/office/drawing/2012/chartStyle",
    "http://schemas.microsoft.com/office/drawing/2012/main",
    "http://schemas.microsoft.com/office/drawing/2012/timeslicer",
    "http://schemas.microsoft.com/office/drawing/2013/main/command",
    "http://schemas.microsoft.com/office/drawing/2014/chart",
    "http://schemas.microsoft.com/office/drawing/2014/chart/ac",
    "http://schemas.microsoft.com/office/drawing/2014/chartex",
    "http://schemas.microsoft.com/office/drawing/2014/main",
    "http://schemas.microsoft.com/office/drawing/2015/06/chart",
    "http://schemas.microsoft.com/office/drawing/2015/9/8/chartex",
    "http://schemas.microsoft.com/office/drawing/2016/11/main",
    "http://schemas.microsoft.com/office/drawing/2016/12/diagram",
    "http://schemas.microsoft.com/office/drawing/2016/5/13/chartex",
    "http://schemas.microsoft.com/office/drawing/2016/SVG/main",
    "http://schemas.microsoft.com/office/drawing/2016/ink",
    "http://schemas.microsoft.com/office/drawing/2017/03/chart",
    "http://schemas.microsoft.com/office/drawing/2017/decorative",
    "http://schemas.microsoft.com/office/drawing/2017/model3d",
    "http://schemas.microsoft.com/office/drawing/2018/animation",
    "http://schemas.microsoft.com/office/drawing/2018/hyperlinkcolor",
    "http://schemas.microsoft.com/office/drawing/2018/sketchyshapes",
    "http://schemas.microsoft.com/office/drawing/2021/scriptlink",
    "http://schemas.microsoft.com/office/drawing/2022/imageformula",
    "http://schemas.microsoft.com/office/excel/2006/main",
    "http://schemas.microsoft.com/office/powerpoint/2010/main",
    "http://schemas.microsoft.com/office/powerpoint/2012/main",
    "http://schemas.microsoft.com/office/powerpoint/2015/main",
    "http://schemas.microsoft.com/office/spreadsheetml/2009/9/ac",
    "http://schemas.microsoft.com/office/spreadsheetml/2009/9/main",
    "http://schemas.microsoft.com/office/spreadsheetml/2010/11/ac",
    "http://schemas.microsoft.com/office/spreadsheetml/2010/11/main",
    "http://schemas.microsoft.com/office/spreadsheetml/2011/1/ac",
    "http://schemas.microsoft.com/office/spreadsheetml/2014/11/main",
    "http://schemas.microsoft.com/office/spreadsheetml/2014/revision",
    "http://schemas.microsoft.com/office/spreadsheetml/2015/02/main",
    "http://schemas.microsoft.com/office/spreadsheetml/2015/revision2",
    "http://schemas.microsoft.com/office/spreadsheetml/2016/pivotdefaultlayout",
    "http://schemas.microsoft.com/office/spreadsheetml/2016/revision10",
    "http://schemas.microsoft.com/office/spreadsheetml/2016/revision3",
    "http://schemas.microsoft.com/office/spreadsheetml/2016/revision6",
    "http://schemas.microsoft.com/office/spreadsheetml/2016/revision9",
    "http://schemas.microsoft.com/office/spreadsheetml/2017/dynamicarray",
    "http://schemas.microsoft.com/office/spreadsheetml/2018/08/main",
    "http://schemas.microsoft.com/office/spreadsheetml/2018/calcfeatures",
    "http://schemas.microsoft.com/office/spreadsheetml/2018/threadedcomments",
    "http://schemas.microsoft.com/office/spreadsheetml/2019/namedsheetviews",
    "http://schemas.microsoft.com/office/spreadsheetml/2020/pivotNov2020",
    "http://schemas.microsoft.com/office/spreadsheetml/2020/threadedcomments2",
    "http://schemas.microsoft.com/office/spreadsheetml/2021/extlinks2021",
    "http://schemas.microsoft.com/office/spreadsheetml/2022/pivotRichData",
    "http://schemas.microsoft.com/office/spreadsheetml/2023/externalCodeService",
    "http://schemas.microsoft.com/office/spreadsheetml/2023/msForms",
    "http://schemas.microsoft.com/office/spreadsheetml/2023/showDataTypeIcons",
    "http://schemas.microsoft.com/office/spreadsheetml/2024/workbookCompatibilityVersion",
    "http://schemas.microsoft.com/office/tasks/2019/documenttasks",
    "http://schemas.microsoft.com/office/thememl/2012/main",
    "http://schemas.microsoft.com/office/visio/2012/main",
    "http://schemas.microsoft.com/office/webextensions/taskpanes/2010/11",
    "http://schemas.microsoft.com/office/webextensions/webextension/2010/11",
    "http://schemas.microsoft.com/office/word/2006/wordml",
    "http://schemas.microsoft.com/office/word/2010/11/wordml",
    "http://schemas.microsoft.com/office/word/2010/wordml",
    "http://schemas.microsoft.com/office/word/2010/wordprocessingCanvas",
    "http://schemas.microsoft.com/office/word/2010/wordprocessingDrawing",
    "http://schemas.microsoft.com/office/word/2010/wordprocessingGroup",
    "http://schemas.microsoft.com/office/word/2010/wordprocessingInk",
    "http://schemas.microsoft.com/office/word/2010/wordprocessingShape",
    "http://schemas.microsoft.com/office/word/2012/wordml",
    "http://schemas.microsoft.com/office/word/2012/wordprocessingDrawing",
    "http://schemas.microsoft.com/office/word/2015/wordml/symex",
    "http://schemas.microsoft.com/office/word/2016/wordml/cid",
    "http://schemas.microsoft.com/office/word/2018/wordml",
    "http://schemas.microsoft.com/office/word/2018/wordml/cex",
    "http://schemas.microsoft.com/office/word/2020/oembed",
    "http://schemas.microsoft.com/office/word/2020/wordml/sdtdatahash",
    "http://schemas.microsoft.com/office/word/2023/wordml/word16du",
    "http://schemas.microsoft.com/office/word/2024/wordml/sdtformatlock",
    "http://schemas.openxmlformats.org/drawingml/2006/chart",
    "http://schemas.openxmlformats.org/drawingml/2006/chartDrawing",
    "http://schemas.openxmlformats.org/drawingml/2006/compatibility",
    "http://schemas.openxmlformats.org/drawingml/2006/diagram",
    "http://schemas.openxmlformats.org/drawingml/2006/lockedCanvas",
    "http://schemas.openxmlformats.org/drawingml/2006/main",
    "http://schemas.openxmlformats.org/drawingml/2006/picture",
    "http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing",
    "http://schemas.openxmlformats.org/drawingml/2006/table",
    "http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing",
    "http://schemas.openxmlformats.org/markup-compatibility/2006",
    "http://schemas.openxmlformats.org/officeDocument/2006/bibliography",
    "http://schemas.openxmlformats.org/officeDocument/2006/customXml",
    "http://schemas.openxmlformats.org/officeDocument/2006/math",
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships",
    "http://schemas.openxmlformats.org/package/2006/digital-signature",
    "http://schemas.openxmlformats.org/package/2006/relationships",
    "http://schemas.openxmlformats.org/presentationml/2006/main",
    "http://schemas.openxmlformats.org/schemaLibrary/2006/main",
    "http://schemas.openxmlformats.org/spreadsheetml/2006/main",
    "http://schemas.openxmlformats.org/wordprocessingml/2006/main",
    "http://www.w3.org/1998/Math/MathML",
    "http://www.w3.org/2001/XMLSchema-instance",
    "http://www.w3.org/2003/InkML",
    "urn:schemas-microsoft-com:office:office",
    "urn:schemas-microsoft-com:office:word",
];

/// Those Word knows and Excel does not.
const ONLY_WORD: &[&str] = &[
    "http://schemas.microsoft.com/office/spreadsheetml/2016/01/main",
    "http://schemas.microsoft.com/office/spreadsheetml/2017/richdata",
    "http://schemas.microsoft.com/office/spreadsheetml/2017/richdata2",
    "http://schemas.microsoft.com/office/spreadsheetml/2020/richdatawebimage",
    "http://schemas.microsoft.com/office/spreadsheetml/2022/featurepropertybag",
    "urn:schemas-microsoft-com:vml",
];

/// Those Excel knows and Word does not.
const ONLY_EXCEL: &[&str] = &[
    "http://schemas.microsoft.com/office/drawing/2015/10/21/chartex",
    "http://schemas.microsoft.com/office/drawing/2016/5/10/chartex",
    "http://schemas.microsoft.com/office/drawing/2016/5/11/chartex",
    "http://schemas.microsoft.com/office/drawing/2016/5/12/chartex",
    "http://schemas.microsoft.com/office/drawing/2016/5/14/chartex",
    "http://schemas.microsoft.com/office/drawing/2016/5/9/chartex",
    "http://schemas.microsoft.com/office/drawing/2020/classificationShape",
    "http://schemas.microsoft.com/office/drawing/2021/livefeed",
    "http://schemas.microsoft.com/office/drawing/2021/oembed",
    "http://schemas.microsoft.com/office/word/2003/wordml",
];

/// Those that programs write, and neither knows.
const NEITHER: &[&str] = &[
    "http://schemas.microsoft.com/office/2006/coverPageProps",
    "http://schemas.microsoft.com/office/2006/metadata/contentType",
    "http://schemas.microsoft.com/office/2006/metadata/properties",
    "http://schemas.microsoft.com/office/drawing/2010/chart",
    "http://schemas.microsoft.com/office/drawing/2010/spreadsheetDrawing",
    "http://schemas.microsoft.com/office/drawing/2019/xlsx",
    "http://schemas.microsoft.com/office/excel/2008/2/main",
    "http://schemas.microsoft.com/office/infopath/2007/PartnerControls",
    "http://schemas.microsoft.com/office/mac/drawingml/2011/main",
    "http://schemas.microsoft.com/office/mac/office/2008/main",
    "http://schemas.microsoft.com/office/word/2008/9/12/wordml",
    "http://schemas.microsoft.com/schemaLibrary/2006/main",
    "http://schemas.openxmlformats.org/officeDocument/2006/characteristics",
    "http://schemas.openxmlformats.org/officeDocument/2006/custom-properties",
    "http://schemas.openxmlformats.org/officeDocument/2006/docPropsVTypes",
    "http://schemas.openxmlformats.org/officeDocument/2006/extended-properties",
    "http://schemas.openxmlformats.org/package/2006/content-types",
    "http://schemas.openxmlformats.org/package/2006/metadata/core-properties",
    "urn:schemas-microsoft-com:mac:vml",
    "urn:schemas-microsoft-com:office:activation",
    "urn:schemas-microsoft-com:office:excel",
    "urn:schemas-microsoft-com:office:powerpoint",
    "urn:schemas-microsoft-com:office:smarttags",
    "urn:schemas-microsoft-com:rowset",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_name_stands_in_one_list() {
        let mut names = [BOTH, ONLY_WORD, ONLY_EXCEL, NEITHER].concat();
        let all = names.len();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), all);
    }

    #[test]
    fn a_name_that_was_not_asked_for_is_not_guessed() {
        let vml = "urn:schemas-microsoft-com:vml";
        for (name, word, excel) in [
            (vml, Some(true), Some(false)),
            (NOT_ASKED_OF_WORD, None, Some(true)),
            (
                "http://schemas.microsoft.com/office/word/2099/wordml",
                None,
                None,
            ),
            ("http://canary.example/odd", Some(false), Some(false)),
        ] {
            assert_eq!(Program::Word.knows(name), word, "{name}");
            assert_eq!(Program::Excel.knows(name), excel, "{name}");
        }
    }
}
