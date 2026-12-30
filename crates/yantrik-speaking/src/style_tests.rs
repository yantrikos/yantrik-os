use super::style::*;

fn file(rows: usize) -> Vec<u8> {
    (0..rows * DIM).flat_map(|i| ((i / DIM) as f32).to_le_bytes()).collect()
}

#[test]
fn a_voice_file_is_rows_of_256_floats_and_a_wrong_size_is_refused() {
    let s = Style::parse(&file(510)).unwrap();
    assert_eq!(s.rows(), 510);
    assert!(Style::parse(&file(510)[..file(510).len() - 4]).is_err());
    assert!(Style::parse(&[]).is_err());
    assert!(Style::parse(&[0; 3]).is_err());
}

#[test]
fn the_row_is_chosen_by_the_length_and_the_last_row_serves_longer_ones() {
    let s = Style::parse(&file(510)).unwrap();
    assert_eq!(s.for_length(0)[0], 0.0);
    assert_eq!(s.for_length(7)[255], 7.0);
    assert_eq!(s.for_length(509)[0], 509.0);
    assert_eq!(s.for_length(100_000)[0], 509.0);
}

#[test]
fn a_voice_file_that_is_not_finite_is_refused() {
    let mut f = file(3);
    f[8..12].copy_from_slice(&f32::NAN.to_le_bytes());
    assert!(Style::parse(&f).is_err());
}
