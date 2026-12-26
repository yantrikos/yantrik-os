//! Towns and cities people travel to, by name. One list, for every part of the shell that needs to know that a word is a place:
//! the trip (a whole-day "Coorg" in a calendar is a place) and anything else that has to tell "Coorg" from "Rent Due".
//!
//! Names are written as people write them, compared whole, any case, accents folded. The list is short on purpose: a town that
//! is not here is still found when anything else of the person's names it (`yantrik-trip`).

/// Towns and cities, as written. A name is here once.
pub const TOWNS: &[&str] = &[
    // India
    "Agra", "Ahmedabad", "Ajmer", "Alleppey", "Alappuzha", "Amritsar", "Aurangabad", "Bangalore", "Bengaluru", "Bhopal", "Bhubaneswar", "Chandigarh", "Chennai",
    "Cochin", "Kochi", "Coimbatore", "Coorg", "Kodagu", "Darjeeling", "Dehradun", "Delhi", "New Delhi", "Dharamshala", "Gangtok", "Goa", "Gokarna", "Guwahati", "Hampi",
    "Hyderabad", "Indore", "Jaipur", "Jaisalmer", "Jodhpur", "Kanpur", "Kodaikanal", "Kolkata", "Calcutta", "Kovalam", "Kozhikode", "Leh", "Lucknow", "Madurai",
    "Manali", "Mangalore", "Mumbai", "Bombay", "Munnar", "Mussoorie", "Mysore", "Mysuru", "Nagpur", "Nainital", "Ooty", "Pondicherry", "Puducherry", "Pune", "Pushkar",
    "Rishikesh", "Shillong", "Shimla", "Srinagar", "Thekkady", "Thiruvananthapuram", "Trivandrum", "Udaipur", "Varanasi", "Vizag", "Visakhapatnam", "Wayanad", "Chikmagalur",
    "Chikkamagaluru", "Hassan", "Belur", "Halebidu", "Badami", "Lonavala", "Mahabalipuram", "Kanyakumari", "Rameswaram", "Tirupati", "Surat", "Vadodara", "Patna",
    // Asia and the Pacific
    "Bangkok", "Phuket", "Chiang Mai", "Bali", "Ubud", "Jakarta", "Singapore", "Kuala Lumpur", "Penang", "Langkawi", "Hanoi", "Ho Chi Minh City", "Da Nang", "Hoi An",
    "Siem Reap", "Phnom Penh", "Kathmandu", "Pokhara", "Thimphu", "Paro", "Colombo", "Kandy", "Galle", "Maldives", "Dhaka", "Karachi", "Lahore", "Dubai", "Abu Dhabi",
    "Doha", "Muscat", "Tokyo", "Kyoto", "Osaka", "Seoul", "Busan", "Beijing", "Shanghai", "Hong Kong", "Macau", "Taipei", "Manila", "Sydney", "Melbourne", "Brisbane",
    "Perth", "Adelaide", "Cairns", "Auckland", "Wellington", "Queenstown", "Christchurch",
    // Europe
    "London", "Edinburgh", "Dublin", "Paris", "Lyon", "Marseille", "Nice", "Amsterdam", "Brussels", "Berlin", "Munich", "Hamburg", "Frankfurt", "Vienna", "Salzburg", "Zurich",
    "Geneva", "Rome", "Milan", "Venice", "Florence", "Naples", "Madrid", "Barcelona", "Seville", "Valencia", "Lisbon", "Porto", "Athens", "Santorini", "Istanbul", "Prague",
    "Budapest", "Warsaw", "Krakow", "Copenhagen", "Stockholm", "Oslo", "Helsinki", "Reykjavik", "Dubrovnik", "Moscow", "Saint Petersburg",
    // The Americas
    "New York", "New York City", "Boston", "Washington", "Chicago", "Miami", "Orlando", "Atlanta", "Dallas", "Houston", "Austin", "Denver", "Seattle", "Portland", "San Francisco",
    "Los Angeles", "San Diego", "Las Vegas", "Honolulu", "Toronto", "Vancouver", "Montreal", "Mexico City", "Cancun", "Havana", "Rio de Janeiro", "Sao Paulo", "Buenos Aires",
    "Lima", "Cusco", "Santiago", "Bogota",
    // Africa and the Middle East
    "Cairo", "Marrakech", "Cape Town", "Nairobi", "Zanzibar", "Johannesburg", "Tel Aviv", "Jerusalem", "Amman", "Petra",
];

fn fold(s: &str) -> String {
    s.split_whitespace()
        .map(|w| w.chars().flat_map(char::to_lowercase).map(|c| match c {
            'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            'ñ' => 'n',
            c => c,
        }).collect::<String>())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Whether `name` is a town or city of the list: whole, any case, accents folded ("coorg", "São Paulo").
pub fn is_town(name: &str) -> bool {
    let want = fold(name);
    !want.is_empty() && TOWNS.iter().any(|t| fold(t) == want)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_town_is_known_whole_in_any_case() {
        for yes in ["Coorg", "coorg", "COORG", "New  York", "São Paulo", "mysore", "Goa"] {
            assert!(is_town(yes), "{yes}");
        }
        for no in ["", "  ", "Good Friday", "Rent Due", "Coor", "Coorg Estate", "Birthday", "Holiday"] {
            assert!(!is_town(no), "{no}");
        }
    }

    #[test]
    fn nothing_is_there_twice_and_every_name_is_plain() {
        let mut seen = std::collections::HashSet::new();
        for t in TOWNS {
            assert!(seen.insert(fold(t)), "{t} is twice");
            assert!(!t.is_empty() && t.chars().all(|c| c.is_alphabetic() || c == ' '), "{t}");
        }
    }
}
