// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! Binary and text STL. The format carries no units; values are millimetres.
//!
//! Format: <https://en.wikipedia.org/wiki/STL_(file_format)>.

use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::Arc;

use glam::{DAffine3, Vec3};
use vulcan_geom::Mesh;

use crate::error::file_name;
use crate::{IO, MeshIoError, write_beside};

#[cfg(test)]
mod tests;

/// Never starts with `solid`, which readers take for the start of a text file.
const HEADER: &[u8] = b"Vulcan Slicer";

/// The bytes of a binary file before its triangles: the header and the triangle count.
const PREFIX: usize = 84;

/// The bytes of one triangle of a binary file.
const RECORD: usize = 50;

/// The bytes at the start of a file that tell text from binary.
const HEAD: u64 = 512;

/// A count above this in a file that is too short for it is taken to be no triangle count, and the
/// file to be no STL file. A binary file of this many triangles has 5 GB.
const MOST_FACES: u32 = 100_000_000;

/// Triangles read or written between two calls of `step`.
const STEP_FACES: usize = 4096;

/// The file being read. Each read first gives `step` the share of the file's length read so far.
pub(crate) struct Watched<'a> {
    file: File,
    /// Bytes read, which passes `len` when a reader reads a part of the file again.
    done: u64,
    len: u64,
    /// Whether `step` asked to stop.
    pub(crate) stopped: bool,
    step: &'a mut dyn FnMut(f32) -> bool,
}

impl<'a> Watched<'a> {
    /// Watches `file`, which has `len` bytes.
    pub(crate) fn new(file: File, len: u64, step: &'a mut dyn FnMut(f32) -> bool) -> Self {
        Self {
            file,
            done: 0,
            len,
            stopped: false,
            step,
        }
    }
}

impl Read for Watched<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let share = (self.done as f32 / self.len as f32).min(1.0);
        self.stopped = self.stopped || !(self.step)(share);
        if self.stopped {
            return Err(io::Error::other("stopped"));
        }
        let count = self.file.read(buffer)?;
        self.done += count as u64;
        Ok(count)
    }
}

impl Seek for Watched<'_> {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        self.file.seek(position)
    }
}

/// How a file holds its triangles.
enum Form {
    /// This many records after the prefix.
    Binary(u32),
    /// Words, from `solid` to `endsolid`.
    Text,
}

/// Reads a binary or text STL file. Each triangle gets three corners of its own, and the normals
/// in the file are ignored: the order of the corners gives the orientation. A triangle with a
/// corner that is not a finite number gets three equal corners at the origin, so that joining equal
/// corners leaves it out and counts it.
///
/// `step` is given the share done, from 0 to 1, and returns false to stop.
pub fn read_stl(path: &Path, step: &mut dyn FnMut(f32) -> bool) -> Result<Mesh, MeshIoError> {
    vulcan_prof::scope!(IO, "io.read_stl");
    let failed = |error| MeshIoError::io(path, &error);
    let mut file = File::open(path).map_err(failed)?;
    let len = file.metadata().map_err(failed)?.len();
    let no_triangles = || MeshIoError::NoTriangles {
        file: file_name(path),
    };
    if len == 0 {
        return Err(no_triangles());
    }
    let mut head = Vec::new();
    (&mut file)
        .take(HEAD)
        .read_to_end(&mut head)
        .map_err(failed)?;
    file.rewind().map_err(failed)?;
    let mut watched = Watched::new(file, len, step);
    let mesh = form(&head, len).and_then(|form| match form {
        Form::Binary(count) => binary(&mut watched, count),
        Form::Text => text(BufReader::with_capacity(1 << 16, &mut watched)),
    });
    if watched.stopped {
        return Err(MeshIoError::Stopped);
    }
    let mesh = mesh.map_err(|error| match error.kind() {
        io::ErrorKind::UnexpectedEof => MeshIoError::TooShort {
            file: file_name(path),
        },
        io::ErrorKind::InvalidData => MeshIoError::NotStl {
            file: file_name(path),
        },
        _ => failed(error),
    })?;
    if mesh.is_empty() {
        return Err(no_triangles());
    }
    Ok(mesh)
}

/// Tells the form of a file of `len` bytes that starts with `head`. It is binary when its size is
/// the one the count in its header gives, whatever the header says. Otherwise a start without
/// control bytes is text, which has to open with `solid`, and anything else is a binary file, which
/// may hold more after its last triangle.
fn form(head: &[u8], len: u64) -> io::Result<Form> {
    let count = head
        .get(PREFIX - 4..PREFIX)
        .and_then(|bytes| bytes.try_into().ok())
        .map(u32::from_le_bytes);
    let size = |count: u32| PREFIX as u64 + RECORD as u64 * u64::from(count);
    if let Some(count) = count.filter(|&count| size(count) == len) {
        return Ok(Form::Binary(count));
    }
    if head.iter().all(|&b| b >= b' ' || b.is_ascii_whitespace()) {
        let start = without_mark(head).trim_ascii_start();
        return match start.first_chunk::<5>() {
            Some(word) if word.eq_ignore_ascii_case(b"solid") => Ok(Form::Text),
            _ => Err(io::ErrorKind::InvalidData.into()),
        };
    }
    match count {
        Some(count) if size(count) <= len => Ok(Form::Binary(count)),
        Some(count) if count > MOST_FACES => Err(io::ErrorKind::InvalidData.into()),
        _ => Err(io::ErrorKind::UnexpectedEof.into()),
    }
}

/// `bytes` without a leading UTF-8 byte order mark.
fn without_mark(bytes: &[u8]) -> &[u8] {
    bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes)
}

/// Adds a triangle with corners of its own to `mesh`.
fn add(mesh: &mut Mesh, mut corners: [Vec3; 3]) {
    if !corners.iter().all(|corner| corner.is_finite()) {
        corners = [Vec3::ZERO; 3];
    }
    let base = mesh.vertices.len() as u32;
    mesh.vertices.extend(corners);
    mesh.faces.push([base, base + 1, base + 2]);
}

/// Reads the `count` triangles of a binary file, which the file is long enough to hold.
fn binary(source: &mut impl Read, count: u32) -> io::Result<Mesh> {
    source.read_exact(&mut [0; PREFIX])?;
    let mut left = count as usize;
    let mut mesh = Mesh::default();
    mesh.vertices.reserve_exact(3 * left);
    mesh.faces.reserve_exact(left);
    let mut chunk = vec![0; STEP_FACES * RECORD];
    while left > 0 {
        let faces = left.min(STEP_FACES);
        let bytes = &mut chunk[..faces * RECORD];
        source.read_exact(bytes)?;
        for record in bytes.as_chunks::<RECORD>().0 {
            // The normal fills the first 12 bytes and two attribute bytes end the record.
            let values = record[12..48].as_chunks::<4>().0;
            let value = |i: usize| f32::from_le_bytes(values[i]);
            add(
                &mut mesh,
                [0, 3, 6].map(|i| Vec3::new(value(i), value(i + 1), value(i + 2))),
            );
        }
        left -= faces;
    }
    Ok(mesh)
}

/// The words of a text file, read one at a time.
struct Words<R> {
    source: R,
    /// The word read last, empty at the end of the file.
    word: Vec<u8>,
    /// Whether the file ends with that word, which may then be cut short.
    last: bool,
}

impl<R: BufRead> Words<R> {
    /// Reads the next word.
    fn read(&mut self) -> io::Result<()> {
        self.word.clear();
        loop {
            let buffer = self.source.fill_buf()?;
            if buffer.is_empty() {
                self.last = true;
                return Ok(());
            }
            let space = if self.word.is_empty() {
                buffer
                    .iter()
                    .take_while(|b| b.is_ascii_whitespace())
                    .count()
            } else {
                0
            };
            let rest = &buffer[space..];
            let end = rest.iter().position(u8::is_ascii_whitespace);
            let part = &rest[..end.unwrap_or(rest.len())];
            self.word.extend_from_slice(part);
            let used = space + part.len();
            self.source.consume(used);
            if end.is_some() {
                self.last = false;
                return Ok(());
            }
        }
    }

    /// Skips the rest of the line, which holds the name of a solid.
    fn skip_line(&mut self) -> io::Result<()> {
        loop {
            let buffer = self.source.fill_buf()?;
            let end = buffer.iter().position(|&b| b == b'\n' || b == b'\r');
            let used = end.unwrap_or(buffer.len());
            let done = end.is_some() || buffer.is_empty();
            self.source.consume(used);
            if done {
                return Ok(());
            }
        }
    }

    /// Whether the word read last is `keyword`, in any case.
    fn is(&self, keyword: &str) -> bool {
        self.word.eq_ignore_ascii_case(keyword.as_bytes())
    }

    /// The error for a word read last that does not belong where it stands.
    fn wrong(&self) -> io::Error {
        if self.last {
            io::ErrorKind::UnexpectedEof.into()
        } else {
            io::ErrorKind::InvalidData.into()
        }
    }

    /// Reads the next word, which has to be `keyword`.
    fn expect(&mut self, keyword: &str) -> io::Result<()> {
        self.read()?;
        if self.is(keyword) {
            Ok(())
        } else {
            Err(self.wrong())
        }
    }

    /// Reads a coordinate. The C runtimes of Microsoft write numbers that are not finite with a
    /// `#`, as in `-1.#IND`, or with a note after `nan`, as in `-nan(ind)`.
    fn coordinate(&mut self) -> io::Result<f32> {
        self.read()?;
        let unsigned = self.word.strip_prefix(b"-").unwrap_or(&self.word);
        let noted_nan = unsigned
            .get(..4)
            .is_some_and(|start| start.eq_ignore_ascii_case(b"nan("));
        std::str::from_utf8(&self.word)
            .ok()
            .and_then(|word| word.parse().ok())
            .or_else(|| (self.word.contains(&b'#') || noted_nan).then_some(f32::NAN))
            .ok_or_else(|| self.wrong())
    }

    /// Reads the three corners of a facet, whose first word has been read.
    fn facet(&mut self) -> io::Result<[Vec3; 3]> {
        self.expect("normal")?;
        for _ in 0..3 {
            self.read()?;
        }
        self.expect("outer")?;
        self.expect("loop")?;
        let mut corners = [Vec3::ZERO; 3];
        for corner in &mut corners {
            self.expect("vertex")?;
            *corner = Vec3::new(self.coordinate()?, self.coordinate()?, self.coordinate()?);
        }
        self.expect("endloop")?;
        self.expect("endfacet")?;
        Ok(corners)
    }
}

/// Reads the triangles of all solids of a text file.
fn text(source: impl BufRead) -> io::Result<Mesh> {
    let mut words = Words {
        source,
        word: Vec::new(),
        last: false,
    };
    let mut mesh = Mesh::default();
    words.read()?;
    loop {
        if !without_mark(&words.word).eq_ignore_ascii_case(b"solid") {
            return Err(words.wrong());
        }
        words.skip_line()?;
        loop {
            words.read()?;
            if words.is("endsolid") {
                break;
            }
            if !words.is("facet") {
                return Err(words.wrong());
            }
            add(&mut mesh, words.facet()?);
        }
        words.skip_line()?;
        words.read()?;
        if words.word.is_empty() {
            return Ok(mesh);
        }
    }
}

/// Writes all bodies, each moved by its transform, into one binary STL file. The file is written
/// beside `path` and then renamed to it, so on a failure or a stop `path` is as it was.
///
/// `step` is given the share done, from 0 to 1, and returns false to stop.
pub fn write_stl(
    path: &Path,
    bodies: &[(Arc<Mesh>, DAffine3)],
    step: &mut dyn FnMut(f32) -> bool,
) -> Result<(), MeshIoError> {
    vulcan_prof::scope!(IO, "io.write_stl");
    let failed = |error| MeshIoError::io(path, &error);
    let total: usize = bodies.iter().map(|(mesh, _)| mesh.faces.len()).sum();
    write_beside(path, failed, |out| {
        let mut header = [0; 80];
        header[..HEADER.len()].copy_from_slice(HEADER);
        out.write_all(&header).map_err(failed)?;
        out.write_all(&(total as u32).to_le_bytes())
            .map_err(failed)?;
        let mut done = 0;
        for (mesh, transform) in bodies {
            // A mirroring transform turns triangles inside out unless two corners swap.
            let mirrored = transform.matrix3.determinant() < 0.0;
            for face in 0..mesh.faces.len() {
                if done % STEP_FACES == 0 && !step(done as f32 / total as f32) {
                    return Err(MeshIoError::Stopped);
                }
                let [a, mut b, mut c] = mesh
                    .corners(face)
                    .map(|corner| transform.transform_point3(corner.as_dvec3()).as_vec3());
                if mirrored {
                    std::mem::swap(&mut b, &mut c);
                }
                let normal = (b - a).cross(c - a).normalize_or_zero();
                let mut record = [0; 50];
                let values = [normal, a, b, c].into_iter().flat_map(|v| v.to_array());
                for (slot, value) in record.as_chunks_mut::<4>().0.iter_mut().zip(values) {
                    *slot = value.to_le_bytes();
                }
                out.write_all(&record).map_err(failed)?;
                done += 1;
            }
        }
        Ok(())
    })
}
