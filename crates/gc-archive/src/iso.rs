//! Read-only reader for disc images (`.iso`): UDF (1.02 - 2.60, Windows install media) and
//! ISO 9660 with Rock Ridge or Joliet names. The image is only read, never mounted, so it
//! also works in WinPE and without a free drive letter.
//!
//! The image is untrusted input: every offset is checked, and directory sizes, extent counts,
//! tree depth and the number of entries are limited.

use std::collections::HashSet;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;
use std::time::SystemTime;

use chrono::{FixedOffset, TimeZone};

const SECTOR: u64 = 2048;
const MAX_DIR_BYTES: u64 = 64 << 20;
const MAX_RUNS: usize = 1 << 20;
const MAX_DEPTH: usize = 128;

/// A contiguous piece of a file: its byte offset in the image (`None`: not recorded, reads as
/// zeros) and its length.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Run {
    offset: Option<u64>,
    len: u64,
}

/// One file or folder of the image; `path` uses `/`.
#[derive(Debug)]
pub(crate) struct Node {
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
    pub modified: Option<SystemTime>,
    pub runs: Vec<Run>,
}

fn bad(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, format!("disc image: {what}"))
}

fn bytes<const N: usize>(b: &[u8], at: usize) -> io::Result<[u8; N]> {
    b.get(at..at + N).and_then(|s| s.try_into().ok()).ok_or_else(|| bad("truncated structure"))
}
fn u16_at(b: &[u8], at: usize) -> io::Result<u16> {
    Ok(u16::from_le_bytes(bytes(b, at)?))
}
fn u32_at(b: &[u8], at: usize) -> io::Result<u32> {
    Ok(u32::from_le_bytes(bytes(b, at)?))
}
fn u64_at(b: &[u8], at: usize) -> io::Result<u64> {
    Ok(u64::from_le_bytes(bytes(b, at)?))
}

struct Image {
    file: File,
    len: u64,
}

impl Image {
    fn read(&mut self, offset: u64, len: u64) -> io::Result<Vec<u8>> {
        if len > MAX_DIR_BYTES || offset.checked_add(len).is_none_or(|end| end > self.len) {
            return Err(bad("data outside the image (file truncated?)"));
        }
        let mut buf = vec![0; len as usize];
        self.file.seek(SeekFrom::Start(offset))?;
        self.file.read_exact(&mut buf)?;
        Ok(buf)
    }

    fn sector(&mut self, number: u64) -> io::Result<Vec<u8>> {
        self.read(number.saturating_mul(SECTOR), SECTOR)
    }

    /// The whole content of a directory.
    fn load(&mut self, runs: &[Run]) -> io::Result<Vec<u8>> {
        let total = runs.iter().fold(0u64, |a, r| a.saturating_add(r.len));
        if total > MAX_DIR_BYTES {
            return Err(bad("directory too large"));
        }
        let mut out = Vec::with_capacity(total as usize);
        for r in runs {
            match r.offset {
                Some(offset) => out.extend(self.read(offset, r.len)?),
                None => out.resize(out.len() + r.len as usize, 0),
            }
        }
        Ok(out)
    }
}

/// Collects the nodes and enforces the entry limit.
struct Tree {
    nodes: Vec<Node>,
    max: usize,
}

impl Tree {
    fn push(&mut self, node: Node) -> io::Result<()> {
        if self.nodes.len() >= self.max {
            return Err(bad("too many entries"));
        }
        self.nodes.push(node);
        Ok(())
    }
}

fn usable(name: &str) -> bool {
    !name.is_empty() && name != "." && name != ".." && !name.contains(['/', '\\', '\0'])
}

fn join(prefix: &str, name: &str) -> String {
    if prefix.is_empty() {
        name.to_owned()
    } else {
        format!("{prefix}/{name}")
    }
}

/// Lists every file and folder of the image. UDF wins over ISO 9660: on Windows media the
/// ISO 9660 part is only a stub that says the disc needs UDF.
pub(crate) fn read_index(path: &Path, max_entries: usize) -> io::Result<Vec<Node>> {
    let file = File::open(path)?;
    let len = file.metadata()?.len();
    let mut image = Image { file, len };
    let mut tree = Tree { nodes: Vec::new(), max: max_entries };
    match find_anchor(&mut image) {
        Some(anchor) => read_udf(&mut image, &anchor, &mut tree)?,
        None => read_iso9660(&mut image, &mut tree)?,
    }
    Ok(tree.nodes)
}

// ---------------------------------------------------------------------------------- UDF

/// The Anchor Volume Descriptor Pointer (tag 2) sits at sector 256 or near the end.
fn find_anchor(image: &mut Image) -> Option<Vec<u8>> {
    let last = (image.len / SECTOR).checked_sub(1)?;
    [Some(256), Some(last), last.checked_sub(256)]
        .into_iter()
        .flatten()
        .find_map(|n| image.sector(n).ok().filter(|s| u16_at(s, 0).ok() == Some(2) && u32_at(s, 12).ok() == u32::try_from(n).ok()))
}

/// How a partition reference number turns into sectors of the image.
enum Map {
    Physical(u64),
    /// UDF 2.50+ metadata partition: a file inside the physical partition; (first sector, count).
    Metadata(Vec<(u64, u64)>),
}

struct Udf {
    maps: Vec<Map>,
}

impl Udf {
    /// Appends `len` bytes starting at logical `block` of partition `part`.
    fn map(&self, part: u16, block: u32, len: u64, out: &mut Vec<Run>) -> io::Result<()> {
        match self.maps.get(part as usize).ok_or_else(|| bad("unknown partition"))? {
            Map::Physical(start) => push_run(out, Some((start + u64::from(block)) * SECTOR), len),
            Map::Metadata(extents) => {
                let (mut block, mut left) = (u64::from(block), len);
                while left > 0 {
                    let mut skip = block;
                    let (first, count) = extents
                        .iter()
                        .find(|(_, count)| {
                            let here = skip < *count;
                            if !here {
                                skip -= count;
                            }
                            here
                        })
                        .ok_or_else(|| bad("block outside the metadata partition"))?;
                    let take = left.min((count - skip) * SECTOR);
                    push_run(out, Some((first + skip) * SECTOR), take)?;
                    left -= take;
                    block += take.div_ceil(SECTOR);
                }
                Ok(())
            }
        }
    }

    fn sector_of(&self, part: u16, block: u32) -> io::Result<u64> {
        let mut run = Vec::new();
        self.map(part, block, SECTOR, &mut run)?;
        run.first().and_then(|r| r.offset).ok_or_else(|| bad("unmapped block"))
    }

    /// Reads the File Entry (or Extended File Entry) at (`part`, `block`).
    fn entry(&self, image: &mut Image, part: u16, block: u32) -> io::Result<Node> {
        let at = self.sector_of(part, block)?;
        let fe = image.read(at, SECTOR)?;
        let (time_at, lengths_at, data_at) = match u16_at(&fe, 0)? {
            261 => (84, 168, 176),
            266 => (92, 208, 216),
            _ => return Err(bad("file entry expected")),
        };
        let is_dir = *fe.get(27).ok_or_else(|| bad("short file entry"))? == 4;
        let ad_type = u16_at(&fe, 34)? & 7;
        let size = u64_at(&fe, 56)?;
        let start = data_at + u32_at(&fe, lengths_at)? as usize;
        let area_len = u32_at(&fe, lengths_at + 4)? as usize;
        let area = start.checked_add(area_len).and_then(|end| fe.get(start..end)).ok_or_else(|| bad("bad allocation descriptors"))?;

        let mut runs = Vec::new();
        if ad_type == 3 {
            // the data is stored inside the file entry itself
            if size > area_len as u64 {
                return Err(bad("embedded file too long"));
            }
            push_run(&mut runs, Some(at + start as u64), size)?;
        } else {
            let ad_len = match ad_type {
                0 => 8,
                1 => 16,
                _ => return Err(bad("unsupported allocation descriptors")),
            };
            let mut area = area.to_vec();
            let (mut pos, mut chained, mut total) = (0, 0, 0u64);
            while pos + ad_len <= area.len() && total < size {
                let raw = u32_at(&area, pos)?;
                let (kind, len) = (raw >> 30, u64::from(raw & 0x3FFF_FFFF));
                if len == 0 {
                    break;
                }
                let lbn = u32_at(&area, pos + 4)?;
                let ad_part = if ad_type == 1 { u16_at(&area, pos + 8)? } else { part };
                pos += ad_len;
                if kind == 3 {
                    // the list of descriptors continues in an Allocation Extent Descriptor
                    chained += 1;
                    let next = image.read(self.sector_of(ad_part, lbn)?, SECTOR)?;
                    if chained > MAX_RUNS / 100 || u16_at(&next, 0)? != 258 {
                        return Err(bad("bad allocation extent"));
                    }
                    let n = u32_at(&next, 20)? as usize;
                    area = next.get(24..24usize.saturating_add(n)).ok_or_else(|| bad("bad allocation extent"))?.to_vec();
                    pos = 0;
                    continue;
                }
                let len = len.min(size - total);
                if kind == 0 {
                    self.map(ad_part, lbn, len, &mut runs)?;
                } else {
                    push_run(&mut runs, None, len)?;
                }
                total += len;
            }
            if total < size {
                return Err(bad("file is missing extents"));
            }
        }
        Ok(Node { path: String::new(), is_dir, size, modified: udf_time(&fe, time_at), runs })
    }
}

/// Appends a run, joining it with the previous one when they touch.
fn push_run(out: &mut Vec<Run>, offset: Option<u64>, len: u64) -> io::Result<()> {
    if len == 0 {
        return Ok(());
    }
    if let Some(last) = out.last_mut() {
        if let (Some(a), Some(b)) = (last.offset, offset) {
            if a + last.len == b {
                last.len += len;
                return Ok(());
            }
        }
    }
    if out.len() >= MAX_RUNS {
        return Err(bad("too many extents"));
    }
    out.push(Run { offset, len });
    Ok(())
}

fn udf_time(b: &[u8], at: usize) -> Option<SystemTime> {
    let t = b.get(at..at + 12)?;
    let type_tz = u16::from_le_bytes([t[0], t[1]]);
    // 12-bit signed minutes from UTC; -2047 means unspecified.
    let mut minutes = i32::from(((type_tz << 4) as i16) >> 4);
    if type_tz >> 12 != 1 || minutes == -2047 {
        minutes = 0;
    }
    let zone = FixedOffset::east_opt(minutes * 60)?;
    zone.with_ymd_and_hms(i16::from_le_bytes([t[2], t[3]]).into(), t[4].into(), t[5].into(), t[6].into(), t[7].into(), t[8].into())
        .single()
        .map(SystemTime::from)
}

/// OSTA compressed Unicode: the first byte tells 8 or 16 (big-endian) bits per character.
fn udf_name(raw: &[u8]) -> Option<String> {
    let (&bits, data) = raw.split_first()?;
    match bits {
        8 => Some(data.iter().map(|&b| char::from(b)).collect()),
        16 => Some(utf16_be(data)),
        _ => None,
    }
}

fn utf16_be(data: &[u8]) -> String {
    let units: Vec<u16> = data.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
    String::from_utf16_lossy(&units)
}

fn read_udf(image: &mut Image, anchor: &[u8], tree: &mut Tree) -> io::Result<()> {
    // Volume Descriptor Sequence: partitions and the logical volume.
    let (vds_len, vds_at) = (u32_at(anchor, 16)?, u32_at(anchor, 20)?);
    let mut partitions: Vec<(u16, u64)> = Vec::new();
    let mut volume = None;
    for i in 0..u64::from(vds_len).div_ceil(SECTOR).min(64) {
        let d = image.sector(u64::from(vds_at) + i)?;
        match u16_at(&d, 0)? {
            5 => partitions.push((u16_at(&d, 22)?, u64::from(u32_at(&d, 188)?))),
            6 => volume = Some(d),
            8 => break,
            _ => {}
        }
    }
    let volume = volume.ok_or_else(|| bad("no logical volume"))?;
    if u64::from(u32_at(&volume, 212)?) != SECTOR {
        return Err(bad("unsupported block size"));
    }
    let start_of = |number: u16| partitions.iter().find(|p| p.0 == number).map(|p| p.1).ok_or_else(|| bad("partition not found"));

    let mut udf = Udf { maps: Vec::new() };
    let mut at = 440;
    for _ in 0..u32_at(&volume, 268)?.min(8) {
        let head: [u8; 2] = bytes(&volume, at)?;
        let map = match head {
            [1, 6] => Map::Physical(start_of(u16_at(&volume, at + 4)?)?),
            [2, 64] => {
                let id: [u8; 23] = bytes(&volume, at + 5)?;
                let start = start_of(u16_at(&volume, at + 38)?)?;
                if id.starts_with(b"*UDF Sparable Partition") {
                    Map::Physical(start)
                } else if id.starts_with(b"*UDF Metadata Partition") {
                    let physical = Udf { maps: vec![Map::Physical(start)] };
                    let meta = physical.entry(image, 0, u32_at(&volume, at + 40)?)?;
                    let extents = meta.runs.iter().filter_map(|r| r.offset.map(|o| (o / SECTOR, r.len.div_ceil(SECTOR)))).collect();
                    Map::Metadata(extents)
                } else {
                    return Err(bad("unsupported UDF partition type (packet-written disc)"));
                }
            }
            _ => return Err(bad("unknown partition map")),
        };
        udf.maps.push(map);
        at += usize::from(head[1]);
    }

    // File Set Descriptor -> root directory.
    let fsd = image.read(udf.sector_of(u16_at(&volume, 256)?, u32_at(&volume, 252)?)?, SECTOR)?;
    if u16_at(&fsd, 0)? != 256 {
        return Err(bad("no file set"));
    }
    let mut folders = vec![(u16_at(&fsd, 408)?, u32_at(&fsd, 404)?, String::new(), 0)];
    let mut seen = HashSet::new();
    while let Some((part, block, prefix, depth)) = folders.pop() {
        if depth > MAX_DEPTH || !seen.insert((part, block)) {
            return Err(bad("folder loop or too deep"));
        }
        let dir = udf.entry(image, part, block)?;
        let data = image.load(&dir.runs)?;
        let mut pos = 0;
        while pos + 38 <= data.len() {
            if u16_at(&data, pos)? != 257 {
                return Err(bad("bad directory"));
            }
            let flags = data[pos + 18];
            let name_len = usize::from(data[pos + 19]);
            let name_at = pos + 38 + usize::from(u16_at(&data, pos + 36)?);
            let (lbn, ad_part) = (u32_at(&data, pos + 24)?, u16_at(&data, pos + 28)?);
            let raw = data.get(name_at..name_at + name_len).ok_or_else(|| bad("bad file name"))?;
            pos += (name_at + name_len - pos + 3) & !3;
            // deleted or the parent link
            if flags & 0x0C != 0 {
                continue;
            }
            let Some(name) = udf_name(raw).filter(|n| usable(n)) else { continue };
            let path = join(&prefix, &name);
            if flags & 0x02 != 0 {
                folders.push((ad_part, lbn, path.clone(), depth + 1));
                let modified = udf.entry(image, ad_part, lbn)?.modified;
                tree.push(Node { path, is_dir: true, size: 0, modified, runs: Vec::new() })?;
            } else {
                let node = udf.entry(image, ad_part, lbn)?;
                tree.push(Node { path, is_dir: false, ..node })?;
            }
        }
    }
    Ok(())
}

// ----------------------------------------------------------------------------- ISO 9660

#[derive(Clone, Copy, PartialEq)]
enum Names {
    Plain,
    Joliet,
    RockRidge,
}

struct Record<'a> {
    offset: u64,
    len: u64,
    flags: u8,
    date: &'a [u8],
    name: &'a [u8],
    system_use: &'a [u8],
}

fn record(r: &[u8]) -> io::Result<Record<'_>> {
    let name_len = usize::from(*r.get(32).ok_or_else(|| bad("short directory record"))?);
    let name = r.get(33..33 + name_len).ok_or_else(|| bad("bad file name"))?;
    let use_at = 33 + name_len + usize::from(name_len % 2 == 0);
    Ok(Record {
        offset: (u64::from(u32_at(r, 2)?) + u64::from(r[1])) * SECTOR,
        len: u64::from(u32_at(r, 10)?),
        flags: r[25],
        date: &r[18..25],
        name,
        system_use: r.get(use_at..).unwrap_or_default(),
    })
}

/// The Rock Ridge (long, case-preserving) name of a record and whether it is a symbolic link,
/// following continuation areas.
fn rock_ridge(image: &mut Image, system_use: &[u8]) -> io::Result<(Option<String>, bool)> {
    let mut area = system_use.to_vec();
    let mut name = Vec::new();
    let mut link = false;
    for _ in 0..16 {
        let mut next = None;
        let mut pos = 0;
        while pos + 4 <= area.len() {
            let len = usize::from(area[pos + 2]);
            if len < 4 || pos + len > area.len() {
                break;
            }
            let entry = &area[pos..pos + len];
            match &entry[..2] {
                b"NM" if len > 5 => name.extend_from_slice(&entry[5..]),
                b"SL" => link = true,
                b"CE" if len >= 28 => next = Some((u64::from(u32_at(entry, 4)?) * SECTOR + u64::from(u32_at(entry, 12)?), u64::from(u32_at(entry, 20)?))),
                _ => {}
            }
            pos += len;
        }
        match next {
            Some((offset, len)) => area = image.read(offset, len)?,
            None => break,
        }
    }
    Ok(((!name.is_empty()).then(|| String::from_utf8_lossy(&name).into_owned()), link))
}

fn iso_time(d: &[u8]) -> Option<SystemTime> {
    // the last byte is the offset from UTC in quarter hours
    let zone = FixedOffset::east_opt(i32::from(d[6] as i8) * 900)?;
    zone.with_ymd_and_hms(1900 + i32::from(d[0]), d[1].into(), d[2].into(), d[3].into(), d[4].into(), d[5].into())
        .single()
        .map(SystemTime::from)
}

fn read_iso9660(image: &mut Image, tree: &mut Tree) -> io::Result<()> {
    let (mut primary, mut joliet) = (None, None);
    for n in 16..80 {
        let d = image.sector(n).map_err(|_| bad("not an ISO 9660 or UDF image"))?;
        if d.get(1..6) != Some(b"CD001") {
            break;
        }
        match d[0] {
            1 => primary = Some(d),
            2 if matches!(&d[88..91], b"%/@" | b"%/C" | b"%/E") => joliet = Some(d),
            255 => break,
            _ => {}
        }
    }
    let primary = primary.ok_or_else(|| bad("not an ISO 9660 or UDF image"))?;
    if u64::from(u16_at(&primary, 128)?) != SECTOR {
        return Err(bad("unsupported block size"));
    }

    // Rock Ridge announces itself with "SP" in the root's own record.
    let root = record(&primary[156..190])?;
    let first = image.read(root.offset, SECTOR)?;
    let dot = first.get(..usize::from(first[0])).ok_or_else(|| bad("bad root folder"))?;
    let (volume, names) = if record(dot)?.system_use.starts_with(b"SP") {
        (&primary, Names::RockRidge)
    } else if let Some(j) = &joliet {
        (j, Names::Joliet)
    } else {
        (&primary, Names::Plain)
    };

    let root = record(&volume[156..190])?;
    let mut folders = vec![(root.offset, root.len, String::new(), 0)];
    let mut seen = HashSet::new();
    while let Some((offset, len, prefix, depth)) = folders.pop() {
        if depth > MAX_DEPTH || !seen.insert(offset) {
            return Err(bad("folder loop or too deep"));
        }
        let data = image.read(offset, len)?;
        let mut pos = 0;
        // a file over 4 GB is written as several records; its pieces collect here
        let mut pieces: Vec<Run> = Vec::new();
        while pos < data.len() {
            let n = usize::from(data[pos]);
            if n == 0 {
                // records do not cross sectors: the rest of this one is padding
                pos = (pos / SECTOR as usize + 1) * SECTOR as usize;
                continue;
            }
            let r = record(data.get(pos..pos + n).ok_or_else(|| bad("bad directory"))?)?;
            pos += n;
            // "." and ".."
            if r.name == [0] || r.name == [1] {
                continue;
            }
            let is_dir = r.flags & 0x02 != 0;
            if !is_dir {
                push_run(&mut pieces, Some(r.offset), r.len)?;
                if r.flags & 0x80 != 0 {
                    continue;
                }
            }
            let runs = std::mem::take(&mut pieces);
            let plain = |text: String| {
                let text = text.rsplit_once(';').map_or(text.as_str(), |(n, _)| n);
                text.strip_suffix('.').unwrap_or(text).to_owned()
            };
            let name = match names {
                Names::Joliet => plain(utf16_be(r.name)),
                Names::Plain => plain(String::from_utf8_lossy(r.name).into_owned()),
                // symbolic links are skipped, as in tar archives
                Names::RockRidge => match rock_ridge(image, r.system_use)? {
                    (_, true) => continue,
                    (Some(name), _) => name,
                    (None, _) => plain(String::from_utf8_lossy(r.name).into_owned()),
                },
            };
            if !usable(&name) {
                continue;
            }
            let path = join(&prefix, &name);
            if is_dir {
                folders.push((r.offset, r.len, path.clone(), depth + 1));
            }
            let size = runs.iter().map(|r| r.len).sum();
            tree.push(Node { path, is_dir, size, modified: iso_time(r.date), runs })?;
        }
    }
    Ok(())
}

// ------------------------------------------------------------------------------ reading

/// Reads one file of the image, run after run. A truncated image is an error, never a
/// silently shorter file.
pub(crate) struct RunReader<'a> {
    file: &'a mut File,
    runs: std::slice::Iter<'a, Run>,
    offset: Option<u64>,
    left: u64,
}

impl<'a> RunReader<'a> {
    pub fn new(file: &'a mut File, runs: &'a [Run]) -> Self {
        Self { file, runs: runs.iter(), offset: None, left: 0 }
    }
}

impl Read for RunReader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        while self.left == 0 {
            let Some(run) = self.runs.next() else { return Ok(0) };
            (self.offset, self.left) = (run.offset, run.len);
            if let Some(offset) = run.offset {
                self.file.seek(SeekFrom::Start(offset))?;
            }
        }
        let want = buf.len().min(usize::try_from(self.left).unwrap_or(usize::MAX));
        let n = match self.offset {
            Some(_) => self.file.read(&mut buf[..want])?,
            None => {
                buf[..want].fill(0);
                want
            }
        };
        if n == 0 && want > 0 {
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "the disc image is truncated"));
        }
        self.left -= n as u64;
        Ok(n)
    }
}
