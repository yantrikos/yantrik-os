//! Finding a timezone from what a person types: a city, a big city, a country.
//!
//! The installer used to ask for `Region/City` and refuse `Chicago` (#1989): a stranger who does
//! not know that Chicago lives under America was stuck. Here "chic" finds `America/Chicago`,
//! "bangalore" finds `Asia/Kolkata` (a city with no zone of its own), "india" finds Kolkata and
//! "germany" finds Berlin and Büsingen. What is stored and handed on is still the IANA name; the
//! label is only for the person to read.
//!
//! No network and no guess from the machine's address: where a machine is stays the person's to
//! say (#1171). The data is the system's own `zone.tab` and `iso3166.tab`, handed in as text, so
//! this file depends on nothing but `std` and the headless UI preview includes it by path, like
//! `installer_rules.rs`.

/// Most matches offered at once: a list a person reads, not a database they scroll.
pub const MAX_MATCHES: usize = 5;

/// One answer: the IANA zone that is stored, and the words the person reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct City {
    /// `America/Chicago`.
    pub zone: String,
    /// `Chicago, United States`.
    pub label: String,
}

/// Big cities that are no zone of their own, with the zone their clocks follow. The order matters
/// twice: it is the order of the matches, and for a country the cities listed first are offered
/// first (a person typing "United States" meets New York before Adak).
const BIG_CITIES: &[(&str, &str)] = &[
    // United States, Eastern.
    ("New York City", "America/New_York"),
    ("Boston", "America/New_York"),
    ("Miami", "America/New_York"),
    ("Atlanta", "America/New_York"),
    ("Washington", "America/New_York"),
    ("Washington DC", "America/New_York"),
    ("Philadelphia", "America/New_York"),
    ("Orlando", "America/New_York"),
    ("Charlotte", "America/New_York"),
    ("Pittsburgh", "America/New_York"),
    ("Raleigh", "America/New_York"),
    ("Cleveland", "America/New_York"),
    // Central.
    ("Dallas", "America/Chicago"),
    ("Houston", "America/Chicago"),
    ("Austin", "America/Chicago"),
    ("San Antonio", "America/Chicago"),
    ("Minneapolis", "America/Chicago"),
    ("Bentonville", "America/Chicago"),
    ("Little Rock", "America/Chicago"),
    ("Nashville", "America/Chicago"),
    ("Milwaukee", "America/Chicago"),
    ("Kansas City", "America/Chicago"),
    ("St Louis", "America/Chicago"),
    ("Saint Louis", "America/Chicago"),
    ("New Orleans", "America/Chicago"),
    ("Oklahoma City", "America/Chicago"),
    // Mountain.
    ("Salt Lake City", "America/Denver"),
    ("Albuquerque", "America/Denver"),
    // Pacific.
    ("San Francisco", "America/Los_Angeles"),
    ("Seattle", "America/Los_Angeles"),
    ("San Diego", "America/Los_Angeles"),
    ("San Jose", "America/Los_Angeles"),
    ("Las Vegas", "America/Los_Angeles"),
    ("Portland", "America/Los_Angeles"),
    ("Sacramento", "America/Los_Angeles"),
    ("Silicon Valley", "America/Los_Angeles"),
    ("Alaska", "America/Anchorage"),
    ("Hawaii", "Pacific/Honolulu"),
    // Canada and Mexico.
    ("Montreal", "America/Toronto"),
    ("Ottawa", "America/Toronto"),
    ("Calgary", "America/Edmonton"),
    ("Guadalajara", "America/Mexico_City"),
    ("Monterrey", "America/Mexico_City"),
    // Brazil.
    ("Rio de Janeiro", "America/Sao_Paulo"),
    ("Brasilia", "America/Sao_Paulo"),
    ("Belo Horizonte", "America/Sao_Paulo"),
    // India.
    ("Mumbai", "Asia/Kolkata"),
    ("Bombay", "Asia/Kolkata"),
    ("Delhi", "Asia/Kolkata"),
    ("New Delhi", "Asia/Kolkata"),
    ("Bangalore", "Asia/Kolkata"),
    ("Bengaluru", "Asia/Kolkata"),
    ("Chennai", "Asia/Kolkata"),
    ("Madras", "Asia/Kolkata"),
    ("Calcutta", "Asia/Kolkata"),
    ("Hyderabad", "Asia/Kolkata"),
    ("Pune", "Asia/Kolkata"),
    ("Ahmedabad", "Asia/Kolkata"),
    ("Jaipur", "Asia/Kolkata"),
    // The rest of Asia.
    ("Beijing", "Asia/Shanghai"),
    ("Shenzhen", "Asia/Shanghai"),
    ("Guangzhou", "Asia/Shanghai"),
    ("Chengdu", "Asia/Shanghai"),
    ("Hangzhou", "Asia/Shanghai"),
    ("Wuhan", "Asia/Shanghai"),
    ("Osaka", "Asia/Tokyo"),
    ("Kyoto", "Asia/Tokyo"),
    ("Yokohama", "Asia/Tokyo"),
    ("Nagoya", "Asia/Tokyo"),
    ("Sapporo", "Asia/Tokyo"),
    ("Busan", "Asia/Seoul"),
    ("Saigon", "Asia/Ho_Chi_Minh"),
    ("Hanoi", "Asia/Ho_Chi_Minh"),
    ("Lahore", "Asia/Karachi"),
    ("Islamabad", "Asia/Karachi"),
    ("Abu Dhabi", "Asia/Dubai"),
    ("Tel Aviv", "Asia/Jerusalem"),
    ("Penang", "Asia/Kuala_Lumpur"),
    ("Bali", "Asia/Makassar"),
    // Europe.
    ("Munich", "Europe/Berlin"),
    ("Frankfurt", "Europe/Berlin"),
    ("Hamburg", "Europe/Berlin"),
    ("Cologne", "Europe/Berlin"),
    ("Stuttgart", "Europe/Berlin"),
    ("München", "Europe/Berlin"),
    ("Muenchen", "Europe/Berlin"),
    ("Köln", "Europe/Berlin"),
    ("Milano", "Europe/Rome"),
    ("Roma", "Europe/Rome"),
    ("Firenze", "Europe/Rome"),
    ("Venezia", "Europe/Rome"),
    ("Napoli", "Europe/Rome"),
    ("Torino", "Europe/Rome"),
    ("Lisboa", "Europe/Lisbon"),
    ("Sevilla", "Europe/Madrid"),
    ("Peking", "Asia/Shanghai"),
    ("Barcelona", "Europe/Madrid"),
    ("Valencia", "Europe/Madrid"),
    ("Seville", "Europe/Madrid"),
    ("Milan", "Europe/Rome"),
    ("Naples", "Europe/Rome"),
    ("Florence", "Europe/Rome"),
    ("Venice", "Europe/Rome"),
    ("Turin", "Europe/Rome"),
    ("Geneva", "Europe/Zurich"),
    ("Lyon", "Europe/Paris"),
    ("Marseille", "Europe/Paris"),
    ("Nice", "Europe/Paris"),
    ("Toulouse", "Europe/Paris"),
    ("Manchester", "Europe/London"),
    ("Edinburgh", "Europe/London"),
    ("Birmingham", "Europe/London"),
    ("Glasgow", "Europe/London"),
    ("Liverpool", "Europe/London"),
    ("Cambridge", "Europe/London"),
    ("Oxford", "Europe/London"),
    ("Leeds", "Europe/London"),
    ("Bristol", "Europe/London"),
    ("Cork", "Europe/Dublin"),
    ("Rotterdam", "Europe/Amsterdam"),
    ("The Hague", "Europe/Amsterdam"),
    ("Antwerp", "Europe/Brussels"),
    ("Gothenburg", "Europe/Stockholm"),
    ("Krakow", "Europe/Warsaw"),
    ("Porto", "Europe/Lisbon"),
    ("Kiev", "Europe/Kyiv"),
    ("Saint Petersburg", "Europe/Moscow"),
    ("St Petersburg", "Europe/Moscow"),
    // Africa and Oceania.
    ("Cape Town", "Africa/Johannesburg"),
    ("Pretoria", "Africa/Johannesburg"),
    ("Durban", "Africa/Johannesburg"),
    ("Abuja", "Africa/Lagos"),
    ("Canberra", "Australia/Sydney"),
    ("Gold Coast", "Australia/Brisbane"),
];

/// Names a person types for a country that the ISO list spells differently: the whole country.
const COUNTRY_ALIASES: &[(&str, &str)] = &[
    ("usa", "US"),
    ("us", "US"),
    ("america", "US"),
    ("states", "US"),
    ("uk", "GB"),
    ("gb", "GB"),
    ("england", "GB"),
    ("scotland", "GB"),
    ("wales", "GB"),
    ("britain", "GB"),
    ("great britain", "GB"),
    ("united kingdom", "GB"),
    ("uae", "AE"),
    ("emirates", "AE"),
    ("holland", "NL"),
    ("korea", "KR"),
    ("south korea", "KR"),
    ("czechia", "CZ"),
    ("turkiye", "TR"),
];

/// What is compared: lower case, without accents, with `_`, `-`, `.` and `,` read as a space and
/// apostrophes dropped. `São_Paulo`, `sao paulo` and `SAO-PAULO` are one text. A `/` stays, so a
/// full zone name `America/Chicago` is still one.
fn fold(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars().flat_map(char::to_lowercase) {
        match c {
            // A combining accent that came as its own character (e + U+0301).
            '\u{300}'..='\u{36f}' => {}
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ą' => out.push('a'),
            'ç' | 'ć' | 'č' => out.push('c'),
            'ď' | 'đ' => out.push('d'),
            'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ė' | 'ę' => out.push('e'),
            'ğ' => out.push('g'),
            'ì' | 'í' | 'î' | 'ï' | 'ī' | 'ı' => out.push('i'),
            'ł' => out.push('l'),
            'ñ' | 'ń' | 'ň' => out.push('n'),
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ő' => out.push('o'),
            'ř' => out.push('r'),
            'š' | 'ś' | 'ş' => out.push('s'),
            'ť' => out.push('t'),
            'ù' | 'ú' | 'û' | 'ü' | 'ū' | 'ů' | 'ű' => out.push('u'),
            'ý' | 'ÿ' => out.push('y'),
            'ž' | 'ź' | 'ż' => out.push('z'),
            'ß' => out.push_str("ss"),
            'æ' => out.push_str("ae"),
            'œ' => out.push_str("oe"),
            '\'' | '\u{2019}' => {}
            '_' | '-' | '.' | ',' => out.push(' '),
            c => out.push(c),
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// One line of zone.tab, read: the zone, its city as a person says it, and its country.
struct Place {
    zone: String,
    /// `Buenos Aires`.
    city: String,
    /// `buenos aires`, folded.
    key: String,
    /// `america/argentina/buenos aires`, folded: what is compared when a `/` was typed.
    full: String,
    cc: String,
    country: String,
}

/// The country as the person says it: iso3166.tab spells three of them in a way nobody types.
fn say_country(iso_name: &str) -> String {
    match iso_name {
        "Britain (UK)" => "United Kingdom".into(),
        "Korea (South)" => "South Korea".into(),
        "Korea (North)" => "North Korea".into(),
        other => other.into(),
    }
}

/// The two tables as one list, in zone.tab's order. A zone whose country iso3166.tab does not
/// know is kept, with the country code as its country, rather than dropped.
fn places(zone_tab: &str, countries: &str) -> Vec<Place> {
    let named: Vec<(&str, &str)> = countries
        .lines()
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| l.split_once('\t'))
        .collect();
    let mut out: Vec<Place> = Vec::new();
    for line in zone_tab.lines().filter(|l| !l.starts_with('#')) {
        let mut cols = line.split('\t');
        let (Some(cc), Some(_coordinates), Some(zone)) = (cols.next(), cols.next(), cols.next()) else {
            continue;
        };
        if zone.is_empty() || out.iter().any(|p| p.zone == zone) {
            continue;
        }
        let city = zone.rsplit('/').next().unwrap_or(zone).replace('_', " ");
        let country = named
            .iter()
            .find(|(code, _)| *code == cc)
            .map_or_else(|| cc.to_string(), |(_, name)| say_country(name.trim()));
        out.push(Place { zone: zone.into(), key: fold(&city), city, full: fold(zone), cc: cc.into(), country });
    }
    out
}

/// A zone name that is no city in zone.tab but that a person may type whole: `UTC`, `Etc/GMT+5`.
/// Never a bare legacy name such as `Japan`, which would come before Tokyo.
fn typed_zone(typed: &str, q: &str) -> Option<String> {
    let t = typed.trim();
    if q == "utc" {
        return Some("UTC".into());
    }
    let shaped = t.contains('/')
        && !t.starts_with('/')
        && !t.contains("..")
        && t.len() <= 64
        && t.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '_' | '+' | '-'));
    shaped.then(|| t.to_string())
}

/// Matches gathered in order, one per zone, no more than [`MAX_MATCHES`], each only if its file is
/// on this system.
struct Offers<'a> {
    found: Vec<City>,
    exists: &'a dyn Fn(&str) -> bool,
}

impl Offers<'_> {
    fn add(&mut self, zone: &str, label: String) {
        if self.found.len() < MAX_MATCHES && !self.found.iter().any(|c| c.zone == zone) && (self.exists)(zone) {
            self.found.push(City { zone: zone.into(), label });
        }
    }
}

/// Whether `q` begins `text` or any word of it (`text` and `q` folded).
fn begins_a_word(text: &str, q: &str) -> bool {
    text.starts_with(q) || text.contains(&format!(" {q}"))
}

/// Up to [`MAX_MATCHES`] places for what was typed, best first. `exists` says whether a zone's
/// file is on this system: a zone it does not know is never offered.
///
/// Order: the city as typed (or a country typed whole), a city that begins so, a big city that begins so, a city with a word
/// that begins so, then the country. Empty for nothing typed.
pub fn find(zone_tab: &str, countries: &str, typed: &str, exists: &dyn Fn(&str) -> bool) -> Vec<City> {
    let q = fold(typed);
    if q.is_empty() {
        return Vec::new();
    }
    let all = places(zone_tab, countries);
    // The big cities that can be placed: their zone must be in the table, which says the country.
    let big: Vec<(&str, &Place)> = BIG_CITIES
        .iter()
        .filter_map(|(name, zone)| all.iter().find(|p| p.zone == *zone).map(|p| (*name, p)))
        .collect();
    let said = |name: &str, p: &Place| format!("{name}, {}", p.country);
    let mut o = Offers { found: Vec::new(), exists };

    // 1. The city exactly (or the whole zone name), then a zone named whole that is in no table.
    for p in &all {
        if p.key == q || p.full == q {
            o.add(&p.zone, said(&p.city, p));
        }
    }
    for (name, p) in &big {
        if fold(name) == q {
            o.add(&p.zone, said(name, p));
        }
    }
    // A country typed whole ("India") is that country before it is a city that begins so
    // (Indianapolis): nobody typing the full name of a country means a town.
    for cc in countries_named(&all, countries, &q, true) {
        offer_country(&mut o, &all, &big, &cc);
    }
    if let Some(zone) = typed_zone(typed, &q).filter(|z| !all.iter().any(|p| &p.zone == z)) {
        o.add(&zone, zone.clone());
    }
    // 2. A city that begins so. A `/` typed means the whole zone name is being typed.
    for p in &all {
        if p.key.starts_with(&q) || (q.contains('/') && p.full.starts_with(&q)) {
            o.add(&p.zone, said(&p.city, p));
        }
    }
    // 3. A big city that begins so.
    for (name, p) in &big {
        if fold(name).starts_with(&q) {
            o.add(&p.zone, said(name, p));
        }
    }
    // 4. A city, then a big city, with a word that begins so: "york" for New York.
    for p in &all {
        if begins_a_word(&p.key, &q) {
            o.add(&p.zone, said(&p.city, p));
        }
    }
    for (name, p) in &big {
        if begins_a_word(&fold(name), &q) {
            o.add(&p.zone, said(name, p));
        }
    }
    // 5. A country: its zones, the ones with a big city of theirs first.
    for cc in countries_named(&all, countries, &q, false) {
        offer_country(&mut o, &all, &big, &cc);
    }
    o.found
}

/// A country's zones, the ones with a big city of theirs first: a person typing "United States"
/// meets New York before Adak.
fn offer_country(o: &mut Offers, all: &[Place], big: &[(&str, &Place)], cc: &str) {
    let mut zones: Vec<&Place> = Vec::new();
    for (_, p) in big {
        if p.cc == cc && !zones.iter().any(|z| z.zone == p.zone) {
            zones.push(p);
        }
    }
    for p in all.iter().filter(|p| p.cc == cc) {
        if !zones.iter().any(|z| z.zone == p.zone) {
            zones.push(p);
        }
    }
    for p in zones {
        o.add(&p.zone, format!("{}, {}", p.city, p.country));
    }
}

/// The codes of the countries a typed text names: an alias (`uk`), or the beginning of the name or
/// of a word of it (`germ`, `korea`). Three letters at least for a beginning: "a" is not a country.
/// With `whole`, only an alias or the whole name.
fn countries_named(all: &[Place], iso: &str, q: &str, whole: bool) -> Vec<String> {
    let mut codes: Vec<String> = Vec::new();
    if let Some((_, cc)) = COUNTRY_ALIASES.iter().find(|(alias, _)| *alias == q) {
        codes.push((*cc).into());
    }
    if q.len() >= 3 {
        let mut by_name: Vec<(String, String)> = Vec::new();
        for line in iso.lines().filter(|l| !l.starts_with('#')) {
            if let Some((cc, name)) = line.split_once('\t') {
                by_name.push((cc.into(), fold(&say_country(name.trim()))));
            }
        }
        // Countries whose name begins so come before those with a word that does.
        for exact in [true, false] {
            for (cc, name) in &by_name {
                let hit = if exact { name == q } else { !whole && (name.starts_with(q) || begins_a_word(name, q)) };
                if hit && !codes.contains(cc) && all.iter().any(|p| &p.cc == cc) {
                    codes.push(cc.clone());
                }
            }
        }
    }
    codes
}

/// The words for a zone already chosen: `Chicago, United States`. `None` when the zone is not in
/// the table (`UTC`), and the caller shows the zone's own name.
pub fn label_for(zone_tab: &str, countries: &str, zone: &str) -> Option<String> {
    places(zone_tab, countries).into_iter().find(|p| p.zone == zone).map(|p| format!("{}, {}", p.city, p.country))
}

/// The one zone a typed text stands for, when it stands for exactly one: every match names the
/// same zone ("Delhi" and "New Delhi" are both Asia/Kolkata). The control surface takes a city
/// only so, because nobody is there to pick from a list.
pub fn sole_zone(matches: &[City]) -> Option<&str> {
    let first = matches.first()?;
    matches.iter().all(|m| m.zone == first.zone).then_some(first.zone.as_str())
}

// ── On this system ──────────────────────────────────────────────────────────────────────────

/// Where the zone database lives on the installer's image.
const ZONEINFO: &str = "/usr/share/zoneinfo";

/// zone.tab and iso3166.tab, read once. Empty when the files are missing, which finds nothing:
/// the row then takes only a zone name typed whole, as before.
fn system_tables() -> &'static (String, String) {
    static TABLES: std::sync::OnceLock<(String, String)> = std::sync::OnceLock::new();
    TABLES.get_or_init(|| {
        let read = |name: &str| std::fs::read_to_string(std::path::Path::new(ZONEINFO).join(name)).unwrap_or_default();
        (read("zone.tab"), read("iso3166.tab"))
    })
}

/// A zone this system has a file for.
fn system_has(zone: &str) -> bool {
    !zone.contains("..") && std::path::Path::new(ZONEINFO).join(zone).is_file()
}

/// [`find`] against this system's own tables and zone files.
pub fn find_on_system(typed: &str) -> Vec<City> {
    let (zone_tab, countries) = system_tables();
    find(zone_tab, countries, typed, &system_has)
}

/// The time now in a zone, 24-hour (`16:05`): the one place that asks the system's clock, and only
/// with `date`, so nothing here needs a time library. `None` for a zone with no file.
fn clock_in(zone: &str) -> Option<String> {
    if !system_has(zone) {
        return None;
    }
    let out = std::process::Command::new("date").arg("+%H:%M").env("TZ", zone).output().ok()?;
    let text = String::from_utf8(out.stdout).ok()?;
    let text = text.trim();
    (out.status.success() && text.len() == 5).then(|| text.to_string())
}

/// What the Review row shows for a zone: `Chicago, United States · 16:05`, or the zone's own name
/// when the tables do not know it (`UTC · 16:05`). Empty for no zone.
pub fn describe_on_system(zone: &str) -> String {
    if zone.is_empty() {
        return String::new();
    }
    let (zone_tab, countries) = system_tables();
    let name = label_for(zone_tab, countries, zone).unwrap_or_else(|| zone.to_string());
    match clock_in(zone) {
        Some(time) => format!("{name} \u{b7} {time}"),
        None => name,
    }
}

/// Why a typed text is no single zone, in words for an agent: the places it could be.
pub fn ambiguity(typed: &str, matches: &[City]) -> String {
    if matches.is_empty() {
        return format!("`{typed}` is not a timezone or a city this system knows; try Region/City, e.g. Europe/Berlin");
    }
    let named: Vec<String> = matches.iter().map(|m| format!("{} ({})", m.zone, m.label)).collect();
    format!("`{typed}` could be more than one place; say which as Region/City: {}", named.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A slice of the real zone.tab: every zone the table below asks for, with its country.
    const ZONE_TAB: &str = "\
# tzdata zone descriptions
AE\t+2518+05518\tAsia/Dubai
AR\t-3436-05827\tAmerica/Argentina/Buenos_Aires\tBuenos Aires (BA, CF)
AU\t-3352+15113\tAustralia/Sydney\tNew South Wales
AU\t-3749+14458\tAustralia/Melbourne\tVictoria
AU\t-2728+15302\tAustralia/Brisbane\tQueensland
AU\t-3157+11551\tAustralia/Perth\tWestern Australia
BE\t+5050+00420\tEurope/Brussels
BR\t-2332-04637\tAmerica/Sao_Paulo\tBrazil (southeast)
CA\t+4339-07923\tAmerica/Toronto\tEastern - ON, QC
CA\t+5333-11328\tAmerica/Edmonton\tMountain - AB
CA\t+4906-12307\tAmerica/Vancouver\tPacific - BC
CH\t+4723+00832\tEurope/Zurich
CN\t+3114+12128\tAsia/Shanghai\tBeijing Time
DE\t+5230+01322\tEurope/Berlin\tmost of Germany
DE\t+4742+00841\tEurope/Busingen\tBuesingen
EG\t+3003+03115\tAfrica/Cairo
ES\t+4024-00341\tEurope/Madrid\tSpain (mainland)
FR\t+4852+00220\tEurope/Paris
GB\t+513030-0000731\tEurope/London
HK\t+2217+11409\tAsia/Hong_Kong
ID\t-0610+10648\tAsia/Jakarta\tJava, Sumatra
ID\t-0507+11924\tAsia/Makassar\tBorneo (east, south), Sulawesi/Celebes, Bali
IE\t+5320-00615\tEurope/Dublin
IL\t+314650+0351326\tAsia/Jerusalem
IN\t+2232+08822\tAsia/Kolkata
IT\t+4154+01229\tEurope/Rome
JP\t+353916+1394441\tAsia/Tokyo
KE\t-0117+03649\tAfrica/Nairobi
KR\t+3733+12658\tAsia/Seoul
MX\t+1924-09909\tAmerica/Mexico_City\tCentral Mexico
MY\t+0310+10142\tAsia/Kuala_Lumpur\tPeninsular Malaysia
NG\t+0627+00324\tAfrica/Lagos
NL\t+5222+00454\tEurope/Amsterdam
NZ\t-3652+17446\tPacific/Auckland\tNew Zealand (most areas)
PK\t+2452+06703\tAsia/Karachi
PL\t+5215+02100\tEurope/Warsaw
PT\t+3843-00908\tEurope/Lisbon\tPortugal (mainland)
RU\t+554521+0373704\tEurope/Moscow\tMSK+00 - Moscow area
SE\t+5920+01803\tEurope/Stockholm
SG\t+0117+10351\tAsia/Singapore
TR\t+4101+02858\tEurope/Istanbul
UA\t+5026+03031\tEurope/Kyiv\tmost of Ukraine
US\t+404251-0740023\tAmerica/New_York\tEastern (most areas)
US\t+421953-0830245\tAmerica/Detroit\tEastern - MI (most areas)
US\t+394421-0843433\tAmerica/Indiana/Indianapolis\tEastern - IN (most areas)
US\t+415100-0873900\tAmerica/Chicago\tCentral (most areas)
US\t+394421-1045903\tAmerica/Denver\tMountain (most areas)
US\t+332654-1120424\tAmerica/Phoenix\tMST - AZ (except Navajo)
US\t+340308-1181434\tAmerica/Los_Angeles\tPacific
US\t+611305-1495401\tAmerica/Anchorage\tAlaska (most areas)
US\t+211825-1575130\tPacific/Honolulu\tHawaii
VN\t+1045+10640\tAsia/Ho_Chi_Minh
ZA\t-2615+02800\tAfrica/Johannesburg
";

    const COUNTRIES: &str = "\
# ISO 3166 alpha-2 country codes
AE\tUnited Arab Emirates
AR\tArgentina
AU\tAustralia
BE\tBelgium
BR\tBrazil
CA\tCanada
CH\tSwitzerland
CN\tChina
DE\tGermany
EG\tEgypt
ES\tSpain
FR\tFrance
GB\tBritain (UK)
HK\tHong Kong
ID\tIndonesia
IE\tIreland
IL\tIsrael
IN\tIndia
IT\tItaly
JP\tJapan
KE\tKenya
KR\tKorea (South)
MX\tMexico
MY\tMalaysia
NG\tNigeria
NL\tNetherlands
NZ\tNew Zealand
PK\tPakistan
PL\tPoland
PT\tPortugal
RU\tRussia
SE\tSweden
SG\tSingapore
TR\tTurkey
UA\tUkraine
US\tUnited States
VN\tVietnam
ZA\tSouth Africa
";

    /// Every zone of the fixture, and the two named whole: a system with all of them.
    fn all_exist(zone: &str) -> bool {
        matches!(zone, "UTC" | "Etc/GMT+5") || ZONE_TAB.lines().any(|l| l.split('\t').nth(2) == Some(zone))
    }

    fn zones(typed: &str) -> Vec<String> {
        find(ZONE_TAB, COUNTRIES, typed, &all_exist).into_iter().map(|c| c.zone).collect()
    }

    fn first(typed: &str) -> Option<City> {
        find(ZONE_TAB, COUNTRIES, typed, &all_exist).into_iter().next()
    }

    /// What a person types, and the zone that must come first. Sixty-odd texts: the ones from
    /// the report, spellings, accents, case, spaces, and every kind of place.
    #[test]
    fn what_people_type_finds_their_zone_first() {
        let table: &[(&str, &str)] = &[
            // The report itself.
            ("Chicago", "America/Chicago"),
            ("chicago", "America/Chicago"),
            ("CHICAGO", "America/Chicago"),
            ("chic", "America/Chicago"),
            ("  Chicago  ", "America/Chicago"),
            ("America/Chicago", "America/Chicago"),
            ("america/chicago", "America/Chicago"),
            ("America/Chic", "America/Chicago"),
            // Cities that are a zone.
            ("Berlin", "Europe/Berlin"),
            ("ber", "Europe/Berlin"),
            ("Paris", "Europe/Paris"),
            ("London", "Europe/London"),
            ("lon", "Europe/London"),
            ("Tokyo", "Asia/Tokyo"),
            ("Sydney", "Australia/Sydney"),
            ("Melbourne", "Australia/Melbourne"),
            ("Kolkata", "Asia/Kolkata"),
            ("New York", "America/New_York"),
            ("new_york", "America/New_York"),
            ("New-York", "America/New_York"),
            ("los ang", "America/Los_Angeles"),
            ("Mexico City", "America/Mexico_City"),
            ("buenos", "America/Argentina/Buenos_Aires"),
            ("Ho Chi Minh", "Asia/Ho_Chi_Minh"),
            ("Sao Paulo", "America/Sao_Paulo"),
            ("São Paulo", "America/Sao_Paulo"),
            ("Zürich", "Europe/Zurich"),
            ("zurich", "Europe/Zurich"),
            ("Kyiv", "Europe/Kyiv"),
            ("Kiev", "Europe/Kyiv"),
            ("Büsingen", "Europe/Busingen"),
            ("Istanbul", "Europe/Istanbul"),
            ("Dubai", "Asia/Dubai"),
            ("Hong Kong", "Asia/Hong_Kong"),
            ("Singapore", "Asia/Singapore"),
            // The beginning of any word of a city.
            ("york", "America/New_York"),
            ("angeles", "America/Los_Angeles"),
            ("chi minh", "Asia/Ho_Chi_Minh"),
            ("paulo", "America/Sao_Paulo"),
            // Big cities that are no zone of their own.
            ("Bangalore", "Asia/Kolkata"),
            ("Bengaluru", "Asia/Kolkata"),
            ("Mumbai", "Asia/Kolkata"),
            ("Delhi", "Asia/Kolkata"),
            ("Chennai", "Asia/Kolkata"),
            ("Hyderabad", "Asia/Kolkata"),
            ("Pune", "Asia/Kolkata"),
            ("San Francisco", "America/Los_Angeles"),
            ("seattle", "America/Los_Angeles"),
            ("San Diego", "America/Los_Angeles"),
            ("Las Vegas", "America/Los_Angeles"),
            ("Dallas", "America/Chicago"),
            ("Houston", "America/Chicago"),
            ("Austin", "America/Chicago"),
            ("Minneapolis", "America/Chicago"),
            ("Bentonville", "America/Chicago"),
            ("Boston", "America/New_York"),
            ("Miami", "America/New_York"),
            ("Atlanta", "America/New_York"),
            ("Washington", "America/New_York"),
            ("Philadelphia", "America/New_York"),
            ("Munich", "Europe/Berlin"),
            ("München", "Europe/Berlin"),
            ("Frankfurt", "Europe/Berlin"),
            ("Hamburg", "Europe/Berlin"),
            ("Barcelona", "Europe/Madrid"),
            ("Milan", "Europe/Rome"),
            ("Geneva", "Europe/Zurich"),
            ("Lyon", "Europe/Paris"),
            ("Manchester", "Europe/London"),
            ("Edinburgh", "Europe/London"),
            ("Beijing", "Asia/Shanghai"),
            ("Shenzhen", "Asia/Shanghai"),
            ("Guangzhou", "Asia/Shanghai"),
            ("Osaka", "Asia/Tokyo"),
            ("Kyoto", "Asia/Tokyo"),
            ("Rio de Janeiro", "America/Sao_Paulo"),
            ("Brasilia", "America/Sao_Paulo"),
            ("Cape Town", "Africa/Johannesburg"),
            ("Montreal", "America/Toronto"),
            // A country.
            ("India", "Asia/Kolkata"),
            ("germany", "Europe/Berlin"),
            ("Japan", "Asia/Tokyo"),
            ("United States", "America/New_York"),
            ("USA", "America/New_York"),
            ("UK", "Europe/London"),
            ("england", "Europe/London"),
            ("South Korea", "Asia/Seoul"),
            ("Switzerland", "Europe/Zurich"),
            ("Vietnam", "Asia/Ho_Chi_Minh"),
            ("Brazil", "America/Sao_Paulo"),
            ("Canada", "America/Toronto"),
            ("Australia", "Australia/Sydney"),
            // Not a zone file in zone.tab, but a zone the person may know by name.
            ("UTC", "UTC"),
            ("utc", "UTC"),
        ];
        assert!(table.len() >= 60, "{} rows", table.len());
        for (typed, want) in table {
            let got = find(ZONE_TAB, COUNTRIES, typed, &all_exist);
            assert_eq!(got.first().map(|c| c.zone.as_str()), Some(*want), "typed {typed:?}, got {got:?}");
        }
    }

    #[test]
    fn labels_say_the_city_and_the_country() {
        assert_eq!(first("chic").unwrap().label, "Chicago, United States");
        assert_eq!(first("Bangalore").unwrap().label, "Bangalore, India", "the city typed, not Kolkata");
        assert_eq!(first("Munich").unwrap().label, "Munich, Germany");
        assert_eq!(first("Buenos Aires").unwrap().label, "Buenos Aires, Argentina");
        assert_eq!(first("Seoul").unwrap().label, "Seoul, South Korea");
        assert_eq!(first("London").unwrap().label, "London, United Kingdom");
        assert_eq!(first("Indianapolis").unwrap().label, "Indianapolis, United States");
        assert_eq!(label_for(ZONE_TAB, COUNTRIES, "America/Chicago").as_deref(), Some("Chicago, United States"));
        assert_eq!(label_for(ZONE_TAB, COUNTRIES, "Asia/Ho_Chi_Minh").as_deref(), Some("Ho Chi Minh, Vietnam"));
        assert_eq!(label_for(ZONE_TAB, COUNTRIES, "UTC"), None);
        assert_eq!(label_for(ZONE_TAB, COUNTRIES, "Mars/Base"), None);
    }

    #[test]
    fn a_country_offers_all_its_zones_the_big_ones_first() {
        assert_eq!(zones("India"), ["Asia/Kolkata", "America/Indiana/Indianapolis"], "the country, then the town that begins so");
        assert_eq!(zones("Germany"), ["Europe/Berlin", "Europe/Busingen"]);
        let us = zones("United States");
        assert_eq!(us.len(), MAX_MATCHES);
        assert_eq!(us[..3], ["America/New_York", "America/Chicago", "America/Denver"]);
    }

    #[test]
    fn matches_come_in_the_promised_order() {
        // An exact city beats a longer one that begins with it.
        let tab = "US\t+0+0\tAmerica/Lima\nUS\t+0+0\tAmerica/Limassol\n";
        let got: Vec<String> = find(tab, "US\tUnited States\n", "lima", &|_| true).into_iter().map(|c| c.zone).collect();
        assert_eq!(got[0], "America/Lima");
        // City beginning before a big city before a word.
        let tab = "US\t+0+0\tAmerica/Boston Harbor\nUS\t+0+0\tAmerica/New_York\nUS\t+0+0\tAmerica/Old_Boston\n";
        let got = find(tab, "US\tUnited States\n", "bos", &|_| true);
        let labels: Vec<&str> = got.iter().map(|c| c.label.as_str()).collect();
        assert_eq!(labels, ["Boston Harbor, United States", "Boston, United States", "Old Boston, United States"]);
    }

    #[test]
    fn at_most_five_and_no_repeats() {
        for typed in ["a", "an", "new", "san", "united", "e", "south"] {
            let got = find(ZONE_TAB, COUNTRIES, typed, &all_exist);
            assert!(got.len() <= MAX_MATCHES, "{typed}: {got:?}");
            for (i, a) in got.iter().enumerate() {
                assert!(!got[i + 1..].contains(a), "{typed}: repeated {a:?}");
            }
        }
    }

    #[test]
    fn a_zone_this_system_lacks_is_not_offered() {
        let only_berlin = |z: &str| z == "Europe/Berlin";
        let got = find(ZONE_TAB, COUNTRIES, "germany", &only_berlin);
        assert_eq!(got.iter().map(|c| c.zone.as_str()).collect::<Vec<_>>(), ["Europe/Berlin"]);
        assert!(find(ZONE_TAB, COUNTRIES, "chicago", &only_berlin).is_empty());
        assert!(find(ZONE_TAB, COUNTRIES, "munich", &only_berlin).iter().all(|c| c.zone == "Europe/Berlin"));
    }

    #[test]
    fn nothing_typed_or_nothing_known_finds_nothing() {
        for typed in ["", "   ", "xyzzy", "Atlantis", "Mars/Base", "12345", "../etc/passwd", "a/b/c/d"] {
            assert!(zones(typed).is_empty(), "{typed:?}: {:?}", zones(typed));
        }
        assert!(find("", "", "chicago", &all_exist).is_empty(), "no table, no answer");
    }

    #[test]
    fn a_zone_name_that_is_in_no_table_is_taken_as_typed() {
        let got = find(ZONE_TAB, COUNTRIES, "Etc/GMT+5", &all_exist);
        assert_eq!(got, [City { zone: "Etc/GMT+5".into(), label: "Etc/GMT+5".into() }]);
        assert!(find(ZONE_TAB, COUNTRIES, "Etc/GMT+5", &|_| false).is_empty());
    }

    #[test]
    fn the_control_surface_takes_a_city_only_when_it_is_unambiguous() {
        let m = |t: &str| find(ZONE_TAB, COUNTRIES, t, &all_exist);
        assert_eq!(sole_zone(&m("Chicago")), Some("America/Chicago"));
        assert_eq!(sole_zone(&m("Delhi")), Some("Asia/Kolkata"), "Delhi and New Delhi are one zone");
        assert_eq!(sole_zone(&m("Germany")), None, "Berlin and Büsingen: ask which");
        assert_eq!(sole_zone(&m("nowhere")), None);
    }

    #[test]
    fn the_big_city_table_is_large_and_clean() {
        assert!(BIG_CITIES.len() >= 80, "{}", BIG_CITIES.len());
        for (name, zone) in BIG_CITIES {
            assert!(!name.is_empty() && name.trim() == *name, "{name:?}");
            assert!(zone.contains('/'), "{name}: {zone}");
        }
        let mut seen: Vec<String> = BIG_CITIES.iter().map(|(n, _)| fold(n)).collect();
        seen.sort();
        let before = seen.len();
        seen.dedup();
        assert_eq!(before, seen.len(), "a city listed twice");
    }

    /// On a machine with the real database: every zone the table names is in zone.tab (a typo
    /// would otherwise be a city that finds nothing), and a few real searches answer.
    #[test]
    fn against_the_real_zone_database_when_there_is_one() {
        let dir = std::path::Path::new("/usr/share/zoneinfo");
        let (Ok(tab), Ok(iso)) = (
            std::fs::read_to_string(dir.join("zone.tab")),
            std::fs::read_to_string(dir.join("iso3166.tab")),
        ) else {
            return;
        };
        for (name, zone) in BIG_CITIES {
            assert!(label_for(&tab, &iso, zone).is_some(), "{name}: {zone} is not in zone.tab");
        }
        let exists = |z: &str| dir.join(z).is_file();
        let got = find(&tab, &iso, "chic", &exists);
        assert_eq!(got.first().map(|c| c.zone.as_str()), Some("America/Chicago"));
        assert_eq!(got[0].label, "Chicago, United States");
        let got = find(&tab, &iso, "germany", &exists);
        assert_eq!(got.iter().map(|c| c.zone.as_str()).collect::<Vec<_>>(), ["Europe/Berlin", "Europe/Busingen"]);
        for typed in ["india", "japan", "brazil", "united states", "uk", "a", "st"] {
            let got = find(&tab, &iso, typed, &exists);
            assert!(!got.is_empty() && got.len() <= MAX_MATCHES, "{typed}: {got:?}");
        }
    }
}
