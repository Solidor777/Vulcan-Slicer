// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! The line filter an OBJ passes through on its way to `tobj`.

use std::io::{self, BufRead, Read};

const KINDS: [&str; 3] = ["vertex", "texture coordinate", "normal"];

/// Passes an OBJ to `tobj` line by line. It refuses a relative face index reaching before the
/// first element, which `tobj` 4.0.5 wraps to a huge index and overflows scaling it
/// (`add_vertex_multi_index`). It also makes `tobj` start a model at each `o` line only: `g`
/// lines are blanked, and each `o` line is given its number in place of its name, so that two
/// objects of one name stay apart.
pub(super) struct ObjLines<R> {
    inner: R,
    line: Vec<u8>,
    at: usize,
    /// `v`, `vt` and `vn` lines read so far, which is what a relative index counts back from.
    counts: [u64; 3],
    names: Vec<String>,
    rejected: Option<String>,
}

impl<R: BufRead> ObjLines<R> {
    pub(super) fn new(inner: R) -> Self {
        Self {
            inner,
            line: Vec::new(),
            at: 0,
            counts: [0; 3],
            names: Vec::new(),
            rejected: None,
        }
    }

    /// Why the filter stopped the read, if it did.
    pub(super) fn rejected(&mut self) -> Option<String> {
        self.rejected.take()
    }

    /// The names of the `o` lines, in the order of their numbers.
    pub(super) fn names(&self) -> &[String] {
        &self.names
    }

    fn pass_line(&mut self) -> Result<(), String> {
        let Ok(text) = std::str::from_utf8(&self.line) else {
            return Ok(());
        };
        let mut words = text.split_whitespace();
        match words.next() {
            Some("v") => self.counts[0] += 1,
            Some("vt") => self.counts[1] += 1,
            Some("vn") => self.counts[2] += 1,
            Some("f" | "l") => return words.try_for_each(|vertex| self.check_vertex(vertex)),
            Some("g") => self.line = b"\n".to_vec(),
            Some("o") => {
                let name = text.trim()[1..].trim().to_owned();
                self.line = format!("o {}\n", self.names.len()).into_bytes();
                self.names.push(name);
            }
            _ => {}
        }
        Ok(())
    }

    fn check_vertex(&self, vertex: &str) -> Result<(), String> {
        for ((kind, count), part) in KINDS.iter().zip(self.counts).zip(vertex.split('/')) {
            let Ok(index) = part.parse::<i64>() else {
                continue;
            };
            if index < 0 && index.unsigned_abs() > count {
                return Err(format!(
                    "face index {index} reaches before the first {kind}, {count} read so far"
                ));
            }
        }
        Ok(())
    }
}

impl<R: BufRead> Read for ObjLines<R> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let available = self.fill_buf()?;
        let amount = available.len().min(out.len());
        out[..amount].copy_from_slice(&available[..amount]);
        self.consume(amount);
        Ok(amount)
    }
}

impl<R: BufRead> BufRead for ObjLines<R> {
    fn fill_buf(&mut self) -> io::Result<&[u8]> {
        if self.at == self.line.len() {
            self.line.clear();
            self.at = 0;
            self.inner.read_until(b'\n', &mut self.line)?;
            if let Err(reason) = self.pass_line() {
                self.line.clear();
                self.rejected = Some(reason.clone());
                return Err(io::Error::new(io::ErrorKind::InvalidData, reason));
            }
        }
        Ok(&self.line[self.at..])
    }

    fn consume(&mut self, amount: usize) {
        self.at = (self.at + amount).min(self.line.len());
    }
}
