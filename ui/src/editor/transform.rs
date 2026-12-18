//! 選取文字的轉換：大小寫、行的排序與去重、去掉外層包覆。
//!
//! 這裡只有「文字進、文字出」的純函式；套用到緩衝區（含復原、選取位置）在 `multi.rs` 與 `lineops.rs`。

/// 大小寫轉換的種類。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaseKind {
    Upper,
    Lower,
    /// 每個字的第一個字母大寫，其餘小寫。
    Title,
}

/// 依 `kind` 轉換大小寫（只影響有大小寫之分的文字，中文等不變）。
pub fn change_case(text: &str, kind: CaseKind) -> String {
    match kind {
        CaseKind::Upper => text.to_uppercase(),
        CaseKind::Lower => text.to_lowercase(),
        CaseKind::Title => {
            let mut out = String::with_capacity(text.len());
            let mut in_word = false;
            for c in text.chars() {
                if c.is_alphanumeric() {
                    if in_word {
                        out.extend(c.to_lowercase());
                    } else {
                        out.extend(c.to_uppercase());
                    }
                    in_word = true;
                } else {
                    // 字中間的撇號（don't、it's）不切開字
                    if !(c == '\'' && in_word) {
                        in_word = false;
                    }
                    out.push(c);
                }
            }
            out
        }
    }
}

/// 把行依文字排序（依字元編碼，穩定排序）；`descending` 為由大到小。
pub fn sort_lines(mut lines: Vec<String>, descending: bool) -> Vec<String> {
    lines.sort();
    if descending {
        lines.reverse();
    }
    lines
}

/// 去掉重複的行，每一行只留第一次出現的，順序不變。
pub fn dedupe_lines(lines: Vec<String>) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    lines
        .into_iter()
        .filter(|l| seen.insert(l.clone()))
        .collect()
}

/// 把行的順序倒過來。
pub fn reverse_lines(mut lines: Vec<String>) -> Vec<String> {
    lines.reverse();
    lines
}

/// 能被「移除外層包覆」認得的（前, 後）。長的放前面，才不會把 `**` 當成兩個單獨的 `*`。
const PAIRS: &[(&str, &str)] = &[
    ("```\n", "\n```"),
    ("**", "**"),
    ("\"", "\""),
    ("'", "'"),
    ("`", "`"),
    ("(", ")"),
    ("[", "]"),
    ("{", "}"),
    ("<", ">"),
];

/// 選取外面（或裡面）有沒有一對包覆。`before` 是選取前面的文字、`after` 是選取後面的文字
/// （各取幾個字元就夠，最長的一對是 4 個字元）。回傳 `(前綴字元數, 後綴字元數, 在選取外面)`。
///
/// 先看選取的外面（選的是括號裡的內容），再看選取本身是否從頭到尾被一對包住（連括號一起選了）。
///
/// `only` 有值時只找這一對（使用者自訂的前後文字），不看內建的清單。
pub fn find_wrapper(
    before: &str,
    selected: &str,
    after: &str,
    only: Option<(&str, &str)>,
) -> Option<(usize, usize, bool)> {
    let custom;
    let pairs: &[(&str, &str)] = match only {
        Some(pair) => {
            custom = [pair];
            &custom
        }
        None => PAIRS,
    };
    for (p, s) in pairs {
        if before.ends_with(p) && after.starts_with(s) {
            return Some((p.chars().count(), s.chars().count(), true));
        }
    }
    for (p, s) in pairs {
        if selected.len() >= p.len() + s.len() && selected.starts_with(p) && selected.ends_with(s) {
            return Some((p.chars().count(), s.chars().count(), false));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn case_conversion_leaves_text_without_case_alone() {
        assert_eq!(change_case("Hello 世界 ß", CaseKind::Upper), "HELLO 世界 SS");
        assert_eq!(change_case("Hello 世界", CaseKind::Lower), "hello 世界");
    }

    #[test]
    fn title_case_capitalizes_each_word_and_keeps_apostrophes_inside_words() {
        assert_eq!(
            change_case("hELLO wORLD, it's a_test 123abc", CaseKind::Title),
            "Hello World, It's A_Test 123abc"
        );
        assert_eq!(change_case("'quoted' word", CaseKind::Title), "'Quoted' Word");
    }

    #[test]
    fn line_operations() {
        assert_eq!(sort_lines(v(&["b", "a", "c", "a"]), false), v(&["a", "a", "b", "c"]));
        assert_eq!(sort_lines(v(&["b", "a", "c"]), true), v(&["c", "b", "a"]));
        assert_eq!(dedupe_lines(v(&["a", "b", "a", "c", "b"])), v(&["a", "b", "c"]));
        assert_eq!(reverse_lines(v(&["1", "2", "3"])), v(&["3", "2", "1"]));
    }

    #[test]
    fn wrapper_outside_the_selection_wins_over_one_inside() {
        // 選的是引號裡面的字
        assert_eq!(find_wrapper("say \"", "hi", "\" ok", None), Some((1, 1, true)));
        // 連括號一起選
        assert_eq!(find_wrapper("x ", "(a)", " y", None), Some((1, 1, false)));
        // 外面有、裡面也有：先拿外面的
        assert_eq!(find_wrapper("(", "(a)", ")", None), Some((1, 1, true)));
        // Markdown 粗體要認成兩個星號，不是兩個一個星號
        assert_eq!(find_wrapper("**", "bold", "**", None), Some((2, 2, true)));
        assert_eq!(find_wrapper("", "**bold**", "", None), Some((2, 2, false)));
        // 程式碼區塊前後各一行
        assert_eq!(find_wrapper("```\n", "code", "\n```", None), Some((4, 4, true)));
    }

    #[test]
    fn a_custom_pair_replaces_the_built_in_list() {
        let pair = Some(("<b>", "</b>"));
        assert_eq!(find_wrapper("x <b>", "hi", "</b> y", pair), Some((3, 4, true)));
        assert_eq!(find_wrapper("", "<b>hi</b>", "", pair), Some((3, 4, false)));
        // 內建的括號不算
        assert_eq!(find_wrapper("(", "hi", ")", pair), None);
    }

    #[test]
    fn no_wrapper_when_only_one_side_matches() {
        assert_eq!(find_wrapper("(", "a", "]", None), None);
        assert_eq!(find_wrapper("", "(a", "", None), None);
        // 只有一個引號不能算「包住」
        assert_eq!(find_wrapper("", "\"", "", None), None);
    }
}
