use std::path::Path;

use little_exif::{exif_tag::ExifTag, metadata::Metadata, rational::uR64};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Location {
    pub latitude: f64,
    pub longitude: f64,
}

impl Location {
    pub fn valid(self) -> bool {
        self.latitude.is_finite()
            && self.longitude.is_finite()
            && (-90.0..=90.0).contains(&self.latitude)
            && (-180.0..=180.0).contains(&self.longitude)
    }

    pub fn iso6709(self) -> String {
        format!("{:+09.5}{:+010.5}/", self.latitude, self.longitude)
    }
}

pub fn read(path: &Path) -> Result<Option<Location>, String> {
    let video = path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("mov") || ext.eq_ignore_ascii_case("mp4"));
    if !video {
        if let Some(location) = read_little_exif(path) {
            return Ok(Some(location));
        }
    }
    let gps = if video {
        match nom_exif::read_track(path) {
            Ok(track) => track.gps_info().cloned(),
            Err(nom_exif::Error::TrackNotFound) => None,
            Err(error) => return Err(error.to_string()),
        }
    } else {
        match nom_exif::read_exif(path) {
            Ok(exif) => exif.gps_info().cloned(),
            Err(nom_exif::Error::ExifNotFound) => None,
            Err(error) => return Err(error.to_string()),
        }
    };
    let parsed = gps.and_then(|gps| {
        let location = Location {
            latitude: gps.latitude_decimal()?,
            longitude: gps.longitude_decimal()?,
        };
        location.valid().then_some(location)
    });
    if parsed.is_some() || video {
        Ok(parsed)
    } else {
        Ok(read_little_exif(path).or(parsed))
    }
}

fn read_little_exif(path: &Path) -> Option<Location> {
    let metadata = Metadata::new_from_path(path).ok()?;
    let latitude = match metadata.get_tag(&ExifTag::GPSLatitude(Vec::new())).next()? {
        ExifTag::GPSLatitude(parts) => decimal(parts)?,
        _ => return None,
    };
    let longitude = match metadata
        .get_tag(&ExifTag::GPSLongitude(Vec::new()))
        .next()?
    {
        ExifTag::GPSLongitude(parts) => decimal(parts)?,
        _ => return None,
    };
    let lat_ref = match metadata
        .get_tag(&ExifTag::GPSLatitudeRef(String::new()))
        .next()?
    {
        ExifTag::GPSLatitudeRef(value) => value,
        _ => return None,
    };
    let lon_ref = match metadata
        .get_tag(&ExifTag::GPSLongitudeRef(String::new()))
        .next()?
    {
        ExifTag::GPSLongitudeRef(value) => value,
        _ => return None,
    };
    let location = Location {
        latitude: if lat_ref.starts_with('S') {
            -latitude
        } else {
            latitude
        },
        longitude: if lon_ref.starts_with('W') {
            -longitude
        } else {
            longitude
        },
    };
    location.valid().then_some(location)
}

fn decimal(parts: &[uR64]) -> Option<f64> {
    if parts.len() != 3 || parts.iter().any(|part| part.denominator == 0) {
        return None;
    }
    let value = |part: &uR64| part.nominator as f64 / part.denominator as f64;
    Some(value(&parts[0]) + value(&parts[1]) / 60.0 + value(&parts[2]) / 3600.0)
}

pub fn write_image(path: &Path, location: Location) -> Result<(), String> {
    if !location.valid() {
        return Err("위도 또는 경도가 올바르지 않습니다.".into());
    }
    let mut metadata = match Metadata::new_from_path(path) {
        Ok(metadata) => metadata,
        Err(error)
            if error.to_string().contains("No EXIF data found")
                || error.to_string().contains("No metadata found") =>
        {
            Metadata::new()
        }
        Err(error) => return Err(format!("이미지 메타데이터를 읽을 수 없습니다: {error}")),
    };
    metadata.set_tag(ExifTag::GPSLatitudeRef(
        if location.latitude >= 0.0 { "N" } else { "S" }.into(),
    ));
    metadata.set_tag(ExifTag::GPSLatitude(dms(location.latitude)));
    metadata.set_tag(ExifTag::GPSLongitudeRef(
        if location.longitude >= 0.0 { "E" } else { "W" }.into(),
    ));
    metadata.set_tag(ExifTag::GPSLongitude(dms(location.longitude)));
    metadata
        .write_to_file(path)
        .map_err(|error| format!("이미지에 위치를 저장할 수 없습니다: {error}"))
}

fn dms(value: f64) -> Vec<uR64> {
    let absolute = value.abs();
    let degrees = absolute.floor();
    let minutes_total = (absolute - degrees) * 60.0;
    let minutes = minutes_total.floor();
    let seconds = ((minutes_total - minutes) * 60.0 * 10_000.0).round();
    [degrees as u32, minutes as u32, seconds as u32]
        .into_iter()
        .enumerate()
        .map(|(index, nominator)| uR64 {
            nominator,
            denominator: if index == 2 { 10_000 } else { 1 },
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jpeg_location_round_trip() {
        let path = std::env::temp_dir().join(format!("mov2mp4-gps-{}.jpg", std::process::id()));
        std::fs::copy(
            concat!(env!("CARGO_MANIFEST_DIR"), "/assets/screenshot.jpg"),
            &path,
        )
        .unwrap();
        let expected = Location {
            latitude: 37.5665,
            longitude: 126.9780,
        };
        write_image(&path, expected).unwrap();
        let actual = read(&path).unwrap().unwrap();
        let _ = std::fs::remove_file(&path);
        assert!((actual.latitude - expected.latitude).abs() < 0.00001);
        assert!((actual.longitude - expected.longitude).abs() < 0.00001);
    }
}
