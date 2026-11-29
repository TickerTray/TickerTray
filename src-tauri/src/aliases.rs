//! Local alias index: everyday words (German and English) and common misspellings mapped to well-known listings,
//! so "welt", "sp500", "schwellenländer" or "appel" find a ticker at once and offline. Symbols, names and kinds were
//! checked against Yahoo's chart endpoint on 2026-11-29; ETF ISINs match the presets so ids agree.
//!
//! Matching ignores case, accents, umlaut spellings and spaces, accepts prefixes (autocomplete from the first letter)
//! and one wrong, missing, extra or swapped letter.

use crate::providers::Hit;

struct Alias {
    symbol: &'static str,
    short: &'static str,
    /// Yahoo's long name, so search results of the same fund collapse with this entry.
    name: &'static str,
    kind: &'static str,
    exchange: &'static str,
    currency: &'static str,
    isin: Option<&'static str>,
    /// Extra words besides the short name and the symbol.
    words: &'static [&'static str],
}

const fn etf(symbol: &'static str, short: &'static str, name: &'static str, isin: &'static str, words: &'static [&'static str]) -> Alias {
    Alias { symbol, short, name, kind: "ETF", exchange: "Xetra", currency: "EUR", isin: Some(isin), words }
}

const fn de(symbol: &'static str, short: &'static str, name: &'static str, words: &'static [&'static str]) -> Alias {
    Alias { symbol, short, name, kind: "EQUITY", exchange: "Xetra", currency: "EUR", isin: None, words }
}

const fn us(symbol: &'static str, short: &'static str, name: &'static str, words: &'static [&'static str]) -> Alias {
    Alias { symbol, short, name, kind: "EQUITY", exchange: "NASDAQ", currency: "USD", isin: None, words }
}

/// Order is popularity: on equal match quality the earlier entry comes first.
const ALIASES: &[Alias] = &[
    etf("EUNL.DE", "MSCI World", "iShares Core MSCI World UCITS ETF USD (Acc)", "IE00B4L5Y983", &["world", "welt", "weltweit", "msci welt", "iwda", "global"]),
    etf("VWCE.DE", "FTSE All-World", "Vanguard FTSE All-World UCITS ETF USD Accumulation", "IE00BK5BQT80", &["all world", "world", "welt", "weltweit", "vanguard", "ftse world", "global"]),
    etf("SXR8.DE", "S&P 500", "iShares Core S&P 500 UCITS ETF USD (Acc)", "IE00B5BMR087", &["sp500", "s&p", "s and p", "standard and poors", "usa", "us", "amerika", "america", "spx"]),
    etf("IS3N.DE", "Emerging Markets", "iShares Core MSCI EM IMI UCITS ETF USD (Acc)", "IE00BKM4GZ66", &["emerging", "em", "msci em", "em imi", "schwellenländer", "schwellenland", "entwicklungsländer"]),
    etf("SXRV.DE", "Nasdaq 100", "iShares NASDAQ 100 UCITS ETF USD (Acc)", "IE00B53SZB19", &["nasdaq", "ndx", "tech", "technologie", "technology"]),
    etf("EXSA.DE", "STOXX Europe 600", "iShares STOXX Europe 600 UCITS ETF (DE) EUR (Dist)", "DE0002635307", &["europe 600", "stoxx 600", "europe", "europa", "stoxx"]),
    etf("EXS1.DE", "DAX", "iShares Core DAX UCITS ETF (DE) EUR (Acc)", "DE0005933931", &["dax", "deutschland", "germany", "deutsche aktien"]),
    Alias {
        symbol: "4GLD.DE",
        short: "Gold",
        name: "Xetra-Gold",
        kind: "EQUITY",
        exchange: "Xetra",
        currency: "EUR",
        isin: Some("DE000A0S9GB0"),
        words: &["gold", "xetra gold", "goldpreis", "edelmetall"],
    },
    Alias { symbol: "BTC-EUR", short: "Bitcoin", name: "Bitcoin EUR", kind: "CRYPTOCURRENCY", exchange: "CCC", currency: "EUR", isin: None, words: &["bitcoin", "btc", "krypto", "crypto"] },
    Alias { symbol: "ETH-EUR", short: "Ethereum", name: "Ethereum EUR", kind: "CRYPTOCURRENCY", exchange: "CCC", currency: "EUR", isin: None, words: &["ethereum", "eth", "ether", "krypto", "crypto"] },
    etf("EUNN.DE", "MSCI Japan IMI", "iShares Core MSCI Japan IMI UCITS ETF USD (Acc)", "IE00B4L5YX21", &["japan", "japan etf", "msci japan", "asien", "asia"]),
    etf("IQQF.DE", "Asia ex Japan", "iShares MSCI AC Far East ex-Japan UCITS ETF USD (Dist)", "IE00B0M63730", &["asia ex japan", "asien ohne japan", "far east", "fernost", "asien", "asia"]),
    Alias { symbol: "^N225", short: "Nikkei 225", name: "Nikkei 225", kind: "INDEX", exchange: "Osaka", currency: "JPY", isin: None, words: &["nikkei", "japan", "japan index"] },
    us("AAPL", "Apple", "Apple Inc.", &["apple", "iphone"]),
    us("MSFT", "Microsoft", "Microsoft Corporation", &["microsoft"]),
    us("NVDA", "Nvidia", "NVIDIA Corporation", &["nvidia"]),
    us("AMZN", "Amazon", "Amazon.com, Inc.", &["amazon"]),
    us("GOOGL", "Alphabet", "Alphabet Inc.", &["alphabet", "google"]),
    us("META", "Meta", "Meta Platforms, Inc.", &["meta", "facebook", "meta platforms"]),
    us("TSLA", "Tesla", "Tesla, Inc.", &["tesla"]),
    de("SAP.DE", "SAP", "SAP SE", &["sap"]),
    de("SIE.DE", "Siemens", "Siemens Aktiengesellschaft", &["siemens"]),
    de("ALV.DE", "Allianz", "Allianz SE", &["allianz"]),
    de("DTE.DE", "Deutsche Telekom", "Deutsche Telekom AG", &["telekom", "deutsche telekom", "t aktie"]),
    de("MBG.DE", "Mercedes-Benz", "Mercedes-Benz Group AG", &["mercedes", "mercedes benz", "daimler", "benz"]),
    de("BMW.DE", "BMW", "Bayerische Motoren Werke Aktiengesellschaft", &["bmw"]),
    de("VOW3.DE", "Volkswagen", "Volkswagen AG", &["volkswagen", "vw"]),
    de("BAS.DE", "BASF", "BASF SE", &["basf"]),
    de("BAYN.DE", "Bayer", "Bayer Aktiengesellschaft", &["bayer"]),
    de("IFX.DE", "Infineon", "Infineon Technologies AG", &["infineon"]),
    de("RHM.DE", "Rheinmetall", "Rheinmetall AG", &["rheinmetall"]),
    de("AIR.DE", "Airbus", "Airbus SE", &["airbus"]),
    de("MUV2.DE", "Munich Re", "Münchener Rückversicherungs-Gesellschaft Aktiengesellschaft in München", &["munich re", "münchener rück", "münchener rückversicherung", "munich"]),
];

/// Words that say what kind of thing the user wants but not which one ("world etf", "apple aktie").
const FILLERS: &[&str] = &["etf", "etfs", "fonds", "fund", "funds", "index", "aktie", "aktien", "stock", "stocks", "share", "shares", "ucits"];

/// Lower case, accents and umlauts folded (both "ä" and "ae" become "a"), everything but letters and digits removed.
pub fn fold(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars().flat_map(char::to_lowercase) {
        match c {
            'ä' | 'á' | 'à' | 'â' | 'å' => out.push('a'),
            'ö' | 'ó' | 'ò' | 'ô' => out.push('o'),
            'ü' | 'ú' | 'ù' | 'û' => out.push('u'),
            'é' | 'è' | 'ê' | 'ë' => out.push('e'),
            'í' | 'ì' | 'î' | 'ï' => out.push('i'),
            'ß' => out.push_str("ss"),
            'ç' => out.push('c'),
            'ñ' => out.push('n'),
            c if c.is_ascii_alphanumeric() => out.push(c),
            _ => {}
        }
    }
    // "ae", "oe", "ue" are how umlauts are typed without them; folded the same way on both sides of a comparison
    out.replace("ae", "a").replace("oe", "o").replace("ue", "u")
}

/// Edit distance with adjacent swaps counted as one edit (optimal string alignment).
fn osa(a: &[char], b: &[char]) -> usize {
    let (n, m) = (a.len(), b.len());
    let mut d = vec![vec![0usize; m + 1]; n + 1];
    for (i, row) in d.iter_mut().enumerate() {
        row[0] = i;
    }
    for j in 0..=m {
        d[0][j] = j;
    }
    for i in 1..=n {
        for j in 1..=m {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            d[i][j] = (d[i - 1][j] + 1).min(d[i][j - 1] + 1).min(d[i - 1][j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                d[i][j] = d[i][j].min(d[i - 2][j - 2] + 1);
            }
        }
    }
    d[n][m]
}

/// How well the folded query matches a folded word: 0 exact, 1 prefix, 2 one typo. None for no match.
fn score(q: &str, w: &str) -> Option<u8> {
    if q.is_empty() || w.is_empty() {
        return None;
    }
    if q == w {
        return Some(0);
    }
    if w.starts_with(q) {
        return Some(1);
    }
    let (q, w): (Vec<char>, Vec<char>) = (q.chars().collect(), w.chars().collect());
    match q.len() {
        // short queries: a typo only against a short whole word, else "app" would match half the table
        0..=2 => None,
        3 => (w.len() <= 4 && osa(&q, &w) <= 1).then_some(2),
        // longer queries: a typo anywhere in what has been typed so far, compared with the word's start
        n => {
            let best = (n - 1..=n + 1).filter(|&l| l <= w.len()).map(|l| osa(&q, &w[..l])).min();
            best.filter(|&d| d <= 1).map(|_| 2)
        }
    }
}

fn query_key(q: &str) -> String {
    let words: Vec<&str> = q.split_whitespace().collect();
    let kept: Vec<&str> = words.iter().copied().filter(|w| !FILLERS.contains(&w.to_lowercase().as_str())).collect();
    fold(&if kept.is_empty() { words } else { kept }.join(" "))
}

fn hit(a: &Alias) -> Hit {
    Hit {
        symbol: a.symbol.into(),
        name: a.name.into(),
        short: a.short.into(),
        exchange: a.exchange.into(),
        kind: a.kind.into(),
        currency: a.currency.into(),
        isin: a.isin.map(Into::into),
        source: "alias".into(),
    }
}

/// Alias entries matching the query, best match first, then in table order.
pub fn lookup(q: &str) -> Vec<Hit> {
    let key = query_key(q);
    if key.is_empty() {
        return Vec::new();
    }
    let mut found: Vec<(u8, usize, &Alias)> = ALIASES
        .iter()
        .enumerate()
        .filter_map(|(i, a)| {
            let base = a.symbol.split('.').next().unwrap_or(a.symbol);
            let words = [a.short, base].into_iter().chain(a.words.iter().copied());
            words.filter_map(|w| score(&key, &fold(w))).min().map(|s| (s, i, a))
        })
        .collect();
    found.sort_by_key(|&(s, i, _)| (s, i));
    found.into_iter().map(|(_, _, a)| hit(a)).collect()
}

/// The alias entry with this ISIN, if any.
pub fn by_isin(isin: &str) -> Option<Hit> {
    ALIASES.iter().find(|a| a.isin.is_some_and(|i| i.eq_ignore_ascii_case(isin))).map(hit)
}

/// The alias entry with exactly this symbol, if any.
pub fn by_symbol(symbol: &str) -> Option<Hit> {
    ALIASES.iter().find(|a| a.symbol.eq_ignore_ascii_case(symbol)).map(hit)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn first(q: &str) -> String {
        lookup(q).first().map(|h| h.symbol.clone()).unwrap_or_default()
    }

    fn all(q: &str) -> Vec<String> {
        lookup(q).into_iter().map(|h| h.symbol).collect()
    }

    #[test]
    fn folds_case_accents_umlauts_and_spaces() {
        assert_eq!(fold("Schwellenländer"), "schwellenlander");
        assert_eq!(fold("schwellenlaender"), "schwellenlander");
        assert_eq!(fold("S&P 500"), "sp500");
        assert_eq!(fold("Münchener Rück"), fold("muenchener rueck"));
        assert_eq!(fold("Straße"), "strasse");
    }

    #[test]
    fn swaps_count_as_one_edit() {
        let c = |s: &str| s.chars().collect::<Vec<_>>();
        assert_eq!(osa(&c("appel"), &c("apple")), 1);
        assert_eq!(osa(&c("abc"), &c("abc")), 0);
        assert_eq!(osa(&c("kitten"), &c("sitting")), 3);
    }

    #[test]
    fn prefixes_autocomplete_from_the_first_letters() {
        assert_eq!(first("m"), "EUNL.DE");
        assert_eq!(first("msci w"), "EUNL.DE");
        assert_eq!(first("nas"), "SXRV.DE");
        assert_eq!(first("bit"), "BTC-EUR");
        assert_eq!(first("eth"), "ETH-EUR");
        assert!(all("a").contains(&"AAPL".to_string()));
        assert!(all("a").contains(&"ALV.DE".to_string()));
    }

    #[test]
    fn everyday_words_in_german_and_english() {
        assert_eq!(all("welt")[..2], ["EUNL.DE".to_string(), "VWCE.DE".to_string()]);
        assert_eq!(first("world etf"), "EUNL.DE");
        assert_eq!(first("s&p"), "SXR8.DE");
        assert_eq!(first("sp500"), "SXR8.DE");
        assert_eq!(first("S&P 500"), "SXR8.DE");
        assert_eq!(first("dax"), "EXS1.DE");
        assert_eq!(first("gold"), "4GLD.DE");
        assert_eq!(first("emerging"), "IS3N.DE");
        assert_eq!(first("europe 600"), "EXSA.DE");
        assert_eq!(first("google"), "GOOGL");
        assert_eq!(first("apple aktie"), "AAPL");
        assert!(all("japan").contains(&"EUNN.DE".to_string()));
        assert!(all("japan").contains(&"^N225".to_string()));
    }

    #[test]
    fn umlauts_typed_any_way() {
        assert_eq!(first("schwellenländer"), "IS3N.DE");
        assert_eq!(first("schwellenlaender"), "IS3N.DE");
        assert_eq!(first("Schwellenlander"), "IS3N.DE");
        assert_eq!(first("münchener"), "MUV2.DE");
        assert_eq!(first("muenchener"), "MUV2.DE");
    }

    #[test]
    fn one_typo_is_forgiven() {
        assert_eq!(first("appel"), "AAPL"); // swapped
        assert_eq!(first("aple"), "AAPL"); // missing
        assert_eq!(first("micorsoft"), "MSFT"); // swapped
        assert_eq!(first("nvidai"), "NVDA");
        assert_eq!(first("bitcion"), "BTC-EUR");
        assert_eq!(first("rheinmetal"), "RHM.DE"); // prefix
        assert_eq!(first("rhienmetall"), "RHM.DE");
        assert_eq!(first("schwelenländer"), "IS3N.DE");
        assert_eq!(first("dxa"), "EXS1.DE");
        assert!(lookup("zzzzzz").is_empty());
        assert!(lookup("appxyz").is_empty()); // two typos
    }

    #[test]
    fn exact_beats_prefix_beats_typo() {
        // "bayer" is a whole word of Bayer and only a prefix elsewhere
        assert_eq!(first("bayer"), "BAYN.DE");
        assert_eq!(first("meta"), "META");
    }

    #[test]
    fn isin_and_symbol_lookup() {
        assert_eq!(by_isin("ie00b4l5y983").map(|h| h.symbol), Some("EUNL.DE".into()));
        assert_eq!(by_symbol("aapl").map(|h| h.short), Some("Apple".into()));
        assert!(by_isin("US0000000000").is_none());
    }
}
