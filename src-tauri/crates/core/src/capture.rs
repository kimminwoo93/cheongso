//! 사진·동영상의 촬영 일시. (FR-0005-12)
//!
//! 파일 안의 메타데이터에서 읽는다. 읽을 수 없으면 `None`이고, 부르는 쪽이 다른 날짜를 쓴다.

use std::fs::{File, Metadata};
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::Path;

use chrono::{DateTime, Datelike, Days, Local, NaiveDate};
use exif::{In, Tag, Value};

/// (연, 월, 일).
pub type Date = (i32, u32, u32);

/// EXIF를 담는 형식. 사진과, TIFF에 바탕을 둔 RAW.
const PHOTO: [&str; 14] = [
    "jpg", "jpeg", "jpe", "heic", "heif", "avif", "png", "webp", "tif", "tiff", "dng", "cr2",
    "nef", "arw",
];
/// 사진은 앞의 이만큼만 본다. EXIF를 읽는 쪽은 형식에 따라 파일을 통째로 메모리에 올리므로
/// (TIFF 전체, 표식이 없는 JPEG 등) 그대로 두면 큰 파일이나 망가진 파일 하나가 메모리를 다 쓴다.
/// 촬영 일시는 파일 앞쪽에 있어서 이 안에 없으면 없는 것으로 본다.
const PHOTO_LIMIT: u64 = 32 * 1024 * 1024;
/// MP4·QuickTime 계열 동영상.
const VIDEO: [&str; 4] = ["mp4", "m4v", "mov", "3gp"];

/// 1904-01-01부터 1970-01-01까지의 초. MP4의 시각은 1904년부터 센다.
const MP4_EPOCH_OFFSET: i64 = 2_082_844_800;
/// 상자를 이보다 많이 지나가면 망가진 파일로 본다.
const MAX_BOXES: usize = 4096;

/// 파일의 촬영 날짜. 확장자가 사진·동영상이 아니거나 메타데이터가 없으면 `None`.
pub fn date(path: &Path) -> Option<Date> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    let extension = extension.as_str();
    let is_photo = PHOTO.contains(&extension);
    if !is_photo && !VIDEO.contains(&extension) {
        return None;
    }
    let metadata = std::fs::metadata(path).ok()?;
    // 클라우드에만 있는 파일은 열면 통째로 내려받는다. 날짜 하나 보려고 그러지 않는다.
    if is_placeholder(&metadata) {
        return None;
    }
    let file = File::open(path).ok()?;
    let found = if is_photo {
        photo(&mut Capped::new(
            BufReader::new(file),
            metadata.len().min(PHOTO_LIMIT),
        ))
    } else {
        video(&mut BufReader::new(file))
    };
    // 시계가 먼 앞날로 맞춰진 카메라의 날짜는 쓰지 않는다.
    let latest = Local::now().date_naive().checked_add_days(Days::new(1))?;
    found.filter(|&(year, month, day)| {
        NaiveDate::from_ymd_opt(year, month, day).is_some_and(|date| date <= latest)
    })
}

/// 내용이 이 컴퓨터에 없고 클라우드에만 있는 파일인가. (iCloud, OneDrive 등)
#[cfg(target_os = "macos")]
fn is_placeholder(metadata: &Metadata) -> bool {
    use std::os::macos::fs::MetadataExt;
    /// `SF_DATALESS`: 내용을 필요할 때 받아 오는 파일.
    const DATALESS: u32 = 0x4000_0000;
    metadata.st_flags() & DATALESS != 0
}

#[cfg(windows)]
fn is_placeholder(metadata: &Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    /// `FILE_ATTRIBUTE_OFFLINE | RECALL_ON_OPEN | RECALL_ON_DATA_ACCESS`
    const RECALL: u32 = 0x1000 | 0x4_0000 | 0x40_0000;
    metadata.file_attributes() & RECALL != 0
}

#[cfg(not(any(target_os = "macos", windows)))]
fn is_placeholder(_: &Metadata) -> bool {
    false
}

/// 앞의 `len`바이트까지만 있는 것처럼 보이게 한다.
struct Capped<R> {
    inner: R,
    at: u64,
    len: u64,
}

impl<R> Capped<R> {
    fn new(inner: R, len: u64) -> Self {
        Self { inner, at: 0, len }
    }

    fn room(&self) -> usize {
        usize::try_from(self.len.saturating_sub(self.at)).unwrap_or(usize::MAX)
    }
}

impl<R: Read> Read for Capped<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let wanted = buf.len().min(self.room());
        let read = self.inner.read(&mut buf[..wanted])?;
        self.at += read as u64;
        Ok(read)
    }
}

impl<R: BufRead> BufRead for Capped<R> {
    fn fill_buf(&mut self) -> io::Result<&[u8]> {
        let room = self.room();
        let buf = self.inner.fill_buf()?;
        Ok(&buf[..buf.len().min(room)])
    }

    fn consume(&mut self, amount: usize) {
        let amount = amount.min(self.room());
        self.inner.consume(amount);
        self.at += amount as u64;
    }
}

impl<R: Seek> Seek for Capped<R> {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let target = match to {
            SeekFrom::Start(at) => Some(at),
            SeekFrom::End(by) => self.len.checked_add_signed(by),
            SeekFrom::Current(by) => self.at.checked_add_signed(by),
        };
        let target = target.ok_or(io::ErrorKind::InvalidInput)?;
        self.at = self.inner.seek(SeekFrom::Start(target))?;
        Ok(self.at)
    }
}

/// EXIF의 촬영 일시. 카메라가 있던 곳의 시각으로 적혀 있으므로 그 날짜를 그대로 쓴다.
fn photo<R: std::io::BufRead + Seek>(reader: &mut R) -> Option<Date> {
    let exif = exif::Reader::new().read_from_container(reader).ok()?;
    [Tag::DateTimeOriginal, Tag::DateTimeDigitized]
        .into_iter()
        .find_map(|tag| {
            let Value::Ascii(lines) = &exif.get_field(tag, In::PRIMARY)?.value else {
                return None;
            };
            let taken = exif::DateTime::from_ascii(lines.first()?).ok()?;
            valid(
                i32::from(taken.year),
                u32::from(taken.month),
                u32::from(taken.day),
            )
        })
}

/// 동영상의 `moov` › `mvhd`에 적힌 만든 시각. UTC로 적혀 있어 이 컴퓨터의 시각으로 바꾼다.
fn video<R: Read + Seek>(reader: &mut R) -> Option<Date> {
    let end = reader.seek(SeekFrom::End(0)).ok()?;
    let (start, end) = find_box(reader, 0, end, b"moov")?;
    let (start, end) = find_box(reader, start, end, b"mvhd")?;
    reader.seek(SeekFrom::Start(start)).ok()?;
    let mut version = [0u8; 4];
    reader.read_exact(&mut version).ok()?;
    // 버전과 시각이 상자 안에 다 들어 있어야 한다.
    let needed = if version[0] == 1 { 12 } else { 8 };
    if end - start < needed {
        return None;
    }
    let seconds = if version[0] == 1 {
        let mut created = [0u8; 8];
        reader.read_exact(&mut created).ok()?;
        u64::from_be_bytes(created)
    } else {
        let mut created = [0u8; 4];
        reader.read_exact(&mut created).ok()?;
        u64::from(u32::from_be_bytes(created))
    };
    if seconds == 0 {
        // 0은 "모름"이다. 그대로 쓰면 1904년이 된다.
        return None;
    }
    let unix = i64::try_from(seconds).ok()?.checked_sub(MP4_EPOCH_OFFSET)?;
    let local = DateTime::from_timestamp(unix, 0)?.with_timezone(&Local);
    valid(local.year(), local.month(), local.day())
}

/// `[from, to)` 안에서 이름이 `kind`인 상자를 찾아 그 내용의 범위를 돌려준다.
fn find_box<R: Read + Seek>(
    reader: &mut R,
    from: u64,
    to: u64,
    kind: &[u8; 4],
) -> Option<(u64, u64)> {
    let mut at = from;
    for _ in 0..MAX_BOXES {
        if at.checked_add(8)? > to {
            return None;
        }
        reader.seek(SeekFrom::Start(at)).ok()?;
        let mut header = [0u8; 8];
        reader.read_exact(&mut header).ok()?;
        let mut size = u64::from(u32::from_be_bytes(header[..4].try_into().ok()?));
        let mut header_len = 8;
        if size == 1 {
            // 크기가 4GB를 넘으면 뒤따르는 8바이트에 적는다.
            let mut large = [0u8; 8];
            reader.read_exact(&mut large).ok()?;
            size = u64::from_be_bytes(large);
            header_len = 16;
        } else if size == 0 {
            // 끝까지 이어지는 상자.
            size = to - at;
        }
        let next = at.checked_add(size)?;
        if size < header_len || next > to {
            return None;
        }
        if &header[4..] == kind {
            return Some((at + header_len, next));
        }
        at = next;
    }
    None
}

/// 있을 수 있는 날짜만 받는다. 시계를 맞추지 않은 카메라는 `0000:00:00` 같은 값을 적는다.
fn valid(year: i32, month: u32, day: u32) -> Option<Date> {
    (year >= 1970 && NaiveDate::from_ymd_opt(year, month, day).is_some())
        .then_some((year, month, day))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::Cursor;
    use tempfile::TempDir;

    /// 촬영 일시만 담은 가장 작은 JPEG. `taken`은 `2021:07:04 09:30:00` 꼴이다.
    pub(crate) fn jpeg(taken: &str) -> Vec<u8> {
        let mut text = taken.as_bytes().to_vec();
        text.push(0);
        let count = text.len() as u32;
        // TIFF 머리(8) + IFD0(2 + 12 + 4) = 26에서 Exif IFD가 시작하고,
        // Exif IFD(2 + 12 + 4) 뒤인 44에 글자가 온다.
        let mut tiff = Vec::new();
        tiff.extend_from_slice(b"II*\0");
        tiff.extend_from_slice(&8u32.to_le_bytes());
        tiff.extend_from_slice(&1u16.to_le_bytes());
        tiff.extend_from_slice(&0x8769u16.to_le_bytes()); // Exif IFD를 가리킨다
        tiff.extend_from_slice(&4u16.to_le_bytes()); // LONG
        tiff.extend_from_slice(&1u32.to_le_bytes());
        tiff.extend_from_slice(&26u32.to_le_bytes());
        tiff.extend_from_slice(&0u32.to_le_bytes());
        tiff.extend_from_slice(&1u16.to_le_bytes());
        tiff.extend_from_slice(&0x9003u16.to_le_bytes()); // DateTimeOriginal
        tiff.extend_from_slice(&2u16.to_le_bytes()); // ASCII
        tiff.extend_from_slice(&count.to_le_bytes());
        tiff.extend_from_slice(&44u32.to_le_bytes());
        tiff.extend_from_slice(&0u32.to_le_bytes());
        tiff.extend_from_slice(&text);

        let mut file = vec![0xFF, 0xD8, 0xFF, 0xE1];
        file.extend_from_slice(&((tiff.len() + 8) as u16).to_be_bytes());
        file.extend_from_slice(b"Exif\0\0");
        file.extend_from_slice(&tiff);
        file.extend_from_slice(&[0xFF, 0xD9]);
        file
    }

    fn boxed(kind: &[u8; 4], content: &[u8]) -> Vec<u8> {
        let mut bytes = ((content.len() + 8) as u32).to_be_bytes().to_vec();
        bytes.extend_from_slice(kind);
        bytes.extend_from_slice(content);
        bytes
    }

    /// 만든 시각만 담은 가장 작은 MP4. `unix`는 1970년부터의 초다.
    pub(crate) fn mp4(unix: i64) -> Vec<u8> {
        let mvhd = mp4_header(unix);
        let mut file = boxed(b"ftyp", b"isom\0\0\0\0");
        file.extend(boxed(b"mdat", &[7u8; 32]));
        file.extend(boxed(b"moov", &boxed(b"mvhd", &mvhd)));
        file
    }

    fn mp4_header(unix: i64) -> Vec<u8> {
        let mut mvhd = vec![0u8; 4];
        mvhd.extend_from_slice(&((unix + MP4_EPOCH_OFFSET) as u32).to_be_bytes());
        mvhd.extend_from_slice(&[0u8; 12]);
        mvhd
    }

    fn noon(year: i32, month: u32, day: u32) -> i64 {
        use chrono::TimeZone;
        Local
            .with_ymd_and_hms(year, month, day, 12, 0, 0)
            .unwrap()
            .timestamp()
    }

    #[test]
    fn a_photo_gives_the_date_written_by_the_camera() {
        let read = |taken: &str| photo(&mut Cursor::new(jpeg(taken)));

        assert_eq!(read("2021:07:04 09:30:00"), Some((2021, 7, 4)));
        // 시계를 맞추지 않았거나 있을 수 없는 날짜는 쓰지 않는다.
        assert_eq!(read("0000:00:00 00:00:00"), None);
        assert_eq!(read("2021:02:30 00:00:00"), None);
        assert_eq!(read("    :  :     :  :  "), None);
        // 사진이 아닌 내용.
        assert_eq!(photo(&mut Cursor::new(b"not an image".to_vec())), None);
        assert_eq!(photo(&mut Cursor::new(vec![0xFF, 0xD8, 0xFF, 0xD9])), None);
    }

    #[test]
    fn a_video_gives_the_day_it_was_recorded() {
        let read = |bytes: Vec<u8>| video(&mut Cursor::new(bytes));

        assert_eq!(read(mp4(noon(2022, 3, 9))), Some((2022, 3, 9)));

        // 64비트로 적은 시각.
        let mut wide = vec![1u8, 0, 0, 0];
        wide.extend_from_slice(&((noon(2023, 1, 2) + MP4_EPOCH_OFFSET) as u64).to_be_bytes());
        wide.extend_from_slice(&[0u8; 12]);
        assert_eq!(
            read(boxed(b"moov", &boxed(b"mvhd", &wide))),
            Some((2023, 1, 2))
        );

        // 시각을 적지 않은 파일(0)과 1970년 이전.
        assert_eq!(read(mp4(-MP4_EPOCH_OFFSET)), None);
        assert_eq!(read(mp4(-MP4_EPOCH_OFFSET + 60)), None);

        // 크기를 64비트로 적은 상자와, 끝까지 이어진다고 적은 상자.
        let moov = boxed(b"moov", &boxed(b"mvhd", &mp4_header(noon(2022, 3, 9))));
        let mut large = 1u32.to_be_bytes().to_vec();
        large.extend_from_slice(b"mdat");
        large.extend_from_slice(&24u64.to_be_bytes());
        large.extend_from_slice(&[7u8; 8]);
        large.extend_from_slice(&moov);
        assert_eq!(read(large), Some((2022, 3, 9)));
        let mut open_ended = boxed(b"ftyp", b"isom");
        open_ended.extend_from_slice(&0u32.to_be_bytes());
        open_ended.extend_from_slice(b"moov");
        open_ended.extend_from_slice(&boxed(b"mvhd", &mp4_header(noon(2022, 3, 9))));
        assert_eq!(read(open_ended), Some((2022, 3, 9)));
    }

    #[test]
    fn a_photo_is_read_only_up_to_the_limit() {
        // 표식이 없는 JPEG와 TIFF는 읽는 쪽이 끝까지 메모리에 올린다. 그 끝을 앞당긴다.
        let mut endless = vec![0xFF, 0xD8];
        endless.extend(std::iter::repeat_n(0u8, 1 << 20));
        endless.extend(jpeg("2021:07:04 09:30:00"));
        let mut capped = Capped::new(Cursor::new(endless.clone()), 4096);
        assert_eq!(photo(&mut capped), None);
        assert!(capped.at <= 4096);
        assert!(capped.inner.position() <= 4096);

        let mut tiff = b"II*\0".to_vec();
        tiff.extend(std::iter::repeat_n(0u8, 1 << 20));
        let mut capped = Capped::new(Cursor::new(tiff), 4096);
        assert_eq!(photo(&mut capped), None);
        assert!(capped.inner.position() <= 4096);

        // 한도 안에 있으면 그대로 읽는다.
        let whole = jpeg("2021:07:04 09:30:00");
        let len = whole.len() as u64;
        assert_eq!(
            photo(&mut Capped::new(Cursor::new(whole), len)),
            Some((2021, 7, 4))
        );
        // 끝에서부터 찾는 쪽에도 한도가 끝으로 보인다.
        let mut capped = Capped::new(Cursor::new(endless), 100);
        assert_eq!(capped.seek(SeekFrom::End(-10)).unwrap(), 90);
        let mut rest = Vec::new();
        capped.read_to_end(&mut rest).unwrap();
        assert_eq!(rest.len(), 10);
        assert!(capped.seek(SeekFrom::End(-200)).is_err());
    }

    #[test]
    fn a_broken_video_is_read_as_having_no_date() {
        let read = |bytes: Vec<u8>| video(&mut Cursor::new(bytes));

        assert_eq!(read(Vec::new()), None);
        assert_eq!(read(b"short".to_vec()), None);
        // moov가 없다.
        assert_eq!(read(boxed(b"ftyp", b"isom")), None);
        // 상자의 크기가 파일보다 크다.
        let mut too_long = 4096u32.to_be_bytes().to_vec();
        too_long.extend_from_slice(b"moov");
        assert_eq!(read(too_long), None);
        // 크기가 머리보다 작아 제자리를 맴도는 상자.
        let mut stuck = 4u32.to_be_bytes().to_vec();
        stuck.extend_from_slice(b"free");
        stuck.extend(mp4(noon(2022, 3, 9)));
        assert_eq!(read(stuck), None);
        // mvhd가 잘렸다.
        assert_eq!(read(boxed(b"moov", &boxed(b"mvhd", &[0, 0]))), None);
    }

    #[test]
    fn only_photos_and_videos_are_opened() {
        let temp = TempDir::new().unwrap();
        let write = |name: &str, bytes: Vec<u8>| {
            let path = temp.path().join(name);
            std::fs::write(&path, bytes).unwrap();
            path
        };

        let photo = jpeg("2021:07:04 09:30:00");
        assert_eq!(date(&write("a.JPG", photo.clone())), Some((2021, 7, 4)));
        assert_eq!(
            date(&write("b.mov", mp4(noon(2022, 3, 9)))),
            Some((2022, 3, 9))
        );
        // 확장자가 사진이 아니면 내용이 사진이어도 읽지 않는다.
        assert_eq!(date(&write("c.txt", photo.clone())), None);
        assert_eq!(date(&write("d", photo)), None);
        // 메타데이터가 없는 사진과 없는 파일.
        assert_eq!(date(&write("e.jpg", vec![0xFF, 0xD8, 0xFF, 0xD9])), None);
        assert_eq!(date(&temp.path().join("gone.jpg")), None);
        // 이름은 JPEG인데 내용은 다른 형식이어도 탈이 없다.
        assert_eq!(date(&write("f.jpg", b"II*\0\0\0\0\0".to_vec())), None);
        // 먼 앞날로 맞춰진 카메라의 날짜는 쓰지 않는다.
        assert_eq!(date(&write("g.jpg", jpeg("2099:01:01 00:00:00"))), None);
    }
}
