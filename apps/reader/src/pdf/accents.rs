//! Letters with accents, and what they are made of. Some fonts draw such a letter as two signs, and
//! name only one of them.

/// The accents of a letter, and the letters that have them: each one without, and then with them. As
/// Unicode's data (version 16) takes the Latin, Greek and Cyrillic ones apart.
const ACCENTED: &[(&str, &str)] = &[
    ("\u{300}", "AÀEÈIÌOÒUÙaàeèiìoòuùNǸnǹЕЀИЍеѐиѝWẀwẁYỲyỳ"),
    (
        "\u{301}",
        "AÁEÉIÍOÓUÚYÝaáeéiíoóuúyýCĆcćLĹlĺNŃnńRŔrŕSŚsśZŹzźGǴgǵÆǼæǽØǾøǿΑΆΕΈΗΉΙΊΟΌΥΎΩΏαάεέηήιίοό\
     υύωώГЃКЌгѓкќKḰkḱMḾmḿPṔpṕWẂwẃ",
    ),
    ("\u{301}\u{307}", "SṤsṥ"),
    (
        "\u{302}",
        "AÂEÊIÎOÔUÛaâeêiîoôuûCĈcĉGĜgĝHĤhĥJĴjĵSŜsŝWŴwŵYŶyŷZẐzẑ",
    ),
    ("\u{302}\u{300}", "AẦaầEỀeềOỒoồ"),
    ("\u{302}\u{301}", "AẤaấEẾeếOỐoố"),
    ("\u{302}\u{303}", "AẪaẫEỄeễOỖoỗ"),
    ("\u{302}\u{309}", "AẨaẩEỂeểOỔoổ"),
    ("\u{303}", "AÃNÑOÕaãnñoõIĨiĩUŨuũVṼvṽEẼeẽYỸyỹ"),
    ("\u{303}\u{301}", "OṌoṍUṸuṹ"),
    ("\u{303}\u{304}", "OȬoȭ"),
    ("\u{303}\u{308}", "OṎoṏ"),
    ("\u{304}", "AĀaāEĒeēIĪiīOŌoōUŪuūÆǢæǣYȲyȳИӢиӣУӮуӯGḠgḡ"),
    ("\u{304}\u{300}", "EḔeḕOṐoṑ"),
    ("\u{304}\u{301}", "EḖeḗOṒoṓ"),
    ("\u{304}\u{308}", "UṺuṻ"),
    ("\u{306}", "AĂaăEĔeĕGĞgğIĬiĭOŎoŏUŬuŭУЎИЙийуўЖӁжӂАӐаӑЕӖеӗ"),
    ("\u{306}\u{300}", "AẰaằ"),
    ("\u{306}\u{301}", "AẮaắ"),
    ("\u{306}\u{303}", "AẴaẵ"),
    ("\u{306}\u{309}", "AẲaẳ"),
    (
        "\u{307}",
        "CĊcċEĖeėGĠgġIİZŻzżAȦaȧOȮoȯBḂbḃDḊdḋFḞfḟHḢhḣMṀmṁNṄnṅPṖpṗRṘrṙSṠsṡTṪtṫWẆwẇXẊxẋYẎyẏſẛ",
    ),
    ("\u{307}\u{304}", "AǠaǡOȰoȱ"),
    (
        "\u{308}",
        "AÄEËIÏOÖUÜaäeëiïoöuüyÿYŸΙΪΥΫιϊυϋЕЁІЇеёіїАӒаӓӘӚәӛЖӜжӝЗӞзӟИӤиӥОӦоӧӨӪөӫЭӬэӭУӰуӱЧӴчӵЫӸыӹ\
     HḦhḧWẄwẅXẌxẍtẗ",
    ),
    ("\u{308}\u{300}", "UǛuǜ"),
    ("\u{308}\u{301}", "UǗuǘιΐυΰIḮiḯ"),
    ("\u{308}\u{304}", "UǕuǖAǞaǟOȪoȫ"),
    ("\u{308}\u{30C}", "UǙuǚ"),
    ("\u{309}", "AẢaảEẺeẻIỈiỉOỎoỏUỦuủYỶyỷ"),
    ("\u{30A}", "AÅaåUŮuůwẘyẙ"),
    ("\u{30A}\u{301}", "AǺaǻ"),
    ("\u{30B}", "OŐoőUŰuűУӲуӳ"),
    (
        "\u{30C}",
        "CČcčDĎdďEĚeěLĽlľNŇnňRŘrřSŠsšTŤtťZŽzžAǍaǎIǏiǐOǑoǒUǓuǔGǦgǧKǨkǩƷǮʒǯjǰHȞhȟ",
    ),
    ("\u{30C}\u{307}", "SṦsṧ"),
    ("\u{30F}", "AȀaȁEȄeȅIȈiȉOȌoȍRȐrȑUȔuȕ"),
    ("\u{311}", "AȂaȃEȆeȇIȊiȋOȎoȏRȒrȓUȖuȗ"),
    ("\u{31B}\u{300}", "OỜoờUỪuừ"),
    ("\u{31B}\u{301}", "OỚoớUỨuứ"),
    ("\u{31B}\u{303}", "OỠoỡUỮuữ"),
    ("\u{31B}\u{309}", "OỞoởUỬuử"),
    ("\u{31B}\u{323}", "OỢoợUỰuự"),
    (
        "\u{323}",
        "BḄbḅDḌdḍHḤhḥKḲkḳLḶlḷMṂmṃNṆnṇRṚrṛSṢsṣTṬtṭVṾvṿWẈwẉZẒzẓAẠaạEẸeẹIỊiịOỌoọUỤuụYỴyỵ",
    ),
    ("\u{323}\u{302}", "AẬaậEỆeệOỘoộ"),
    ("\u{323}\u{304}", "LḸlḹRṜrṝ"),
    ("\u{323}\u{306}", "AẶaặ"),
    ("\u{323}\u{307}", "SṨsṩ"),
    ("\u{324}", "UṲuṳ"),
    ("\u{325}", "AḀaḁ"),
    ("\u{326}", "SȘsșTȚtț"),
    ("\u{327}", "CÇcçGĢgģKĶkķLĻlļNŅnņRŖrŗSŞsşTŢtţEȨeȩDḐdḑHḨhḩ"),
    ("\u{327}\u{301}", "CḈcḉ"),
    ("\u{327}\u{306}", "EḜeḝ"),
    ("\u{328}", "AĄaąEĘeęIĮiįUŲuųOǪoǫ"),
    ("\u{328}\u{304}", "OǬoǭ"),
    ("\u{32D}", "DḒdḓEḘeḙLḼlḽNṊnṋTṰtṱUṶuṷ"),
    ("\u{32E}", "HḪhḫ"),
    ("\u{330}", "EḚeḛIḬiḭUṴuṵ"),
    ("\u{331}", "BḆbḇDḎdḏKḴkḵLḺlḻNṈnṉRṞrṟTṮtṯZẔzẕhẖ"),
];

/// A letter without its accents, and these. `None` for one that has none.
pub fn without_accents(letter: char) -> Option<(char, &'static str)> {
    ACCENTED.iter().find_map(|(accents, letters)| {
        let letters: Vec<char> = letters.chars().collect();
        let (pairs, _) = letters.as_chunks::<2>();
        let [plain, _] = pairs.iter().find(|[_, own]| *own == letter)?;
        Some((*plain, *accents))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::seen::is_an_accent;

    #[test]
    fn letters_are_taken_apart_as_unicode_does() {
        for (letter, own) in [
            ('Å', ('A', "\u{30A}")),
            ('Ș', ('S', "\u{326}")),
            ('Ş', ('S', "\u{327}")),
            ('Ấ', ('A', "\u{302}\u{301}")),
            ('Ậ', ('A', "\u{323}\u{302}")),
            ('Й', ('И', "\u{306}")),
            ('Ώ', ('Ω', "\u{301}")),
        ] {
            assert_eq!(without_accents(letter), Some(own), "{letter}");
        }
        for letter in ['A', 'Ø', 'Ł', 'ß', '1', ' ', '\u{301}'] {
            assert_eq!(without_accents(letter), None, "{letter}");
        }
    }

    #[test]
    fn each_letter_is_named_once_and_with_accents_alone() {
        let mut all = std::collections::BTreeSet::new();
        for (accents, letters) in ACCENTED {
            assert!(accents.chars().all(is_an_accent), "{letters}");
            assert_eq!(letters.chars().count() % 2, 0, "{letters}");
            let letters: Vec<char> = letters.chars().collect();
            for [plain, own] in letters.as_chunks::<2>().0 {
                assert!(plain.is_alphabetic() && own.is_alphabetic());
                assert_eq!(plain.is_uppercase(), own.is_uppercase(), "{own}");
                assert_eq!(without_accents(*plain), None, "{own}");
                assert!(all.insert(*own), "{own}");
            }
        }
        assert_eq!(all.len(), 563);
    }
}
