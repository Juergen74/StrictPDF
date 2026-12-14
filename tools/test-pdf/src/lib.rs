//! A small PDF writer for tests: fixtures are built, not hand-counted.
//!
//! Test-only, never a dependency of a StrictPDF crate (only a
//! dev-dependency). It writes exactly what it is told, including invalid
//! structures, and checks nothing.

#![allow(clippy::panic)]

#[derive(Debug, Clone, Copy)]
pub enum E {
    Free(u64, u16),
    Used(usize),
    UsedGen(usize, u16),
    Comp(u32, u64),
}

#[derive(Debug, Clone)]
pub struct Pdf {
    pub bytes: Vec<u8>,
}

impl Default for Pdf {
    fn default() -> Self {
        Self::new()
    }
}

impl Pdf {
    pub fn new() -> Self {
        Self {
            bytes: b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n".to_vec(),
        }
    }

    pub fn at(&self) -> usize {
        self.bytes.len()
    }

    pub fn raw(&mut self, bytes: &[u8]) -> &mut Self {
        self.bytes.extend_from_slice(bytes);
        self
    }

    pub fn obj(&mut self, number: u32, body: &str) -> usize {
        self.obj_gen(number, 0, body)
    }

    pub fn obj_gen(&mut self, number: u32, generation: u16, body: &str) -> usize {
        let at = self.at();
        self.raw(format!("{number} {generation} obj\n{body}\nendobj\n").as_bytes());
        at
    }

    pub fn stream_obj(&mut self, number: u32, dict: &str, data: &[u8]) -> usize {
        let at = self.at();
        self.raw(
            format!(
                "{number} 0 obj\n<< {dict} /Length {} >>\nstream\n",
                data.len()
            )
            .as_bytes(),
        );
        self.raw(data);
        self.raw(b"\nendstream\nendobj\n");
        at
    }

    /// A classic section and footer. Returns the xref offset.
    pub fn classic(&mut self, entries: &[(u32, E)], trailer: &str) -> usize {
        let at = self.at();
        let mut sorted = entries.to_vec();
        sorted.sort_by_key(|e| e.0);
        self.raw(b"xref\n");
        let mut i = 0;
        while i < sorted.len() {
            let mut j = i + 1;
            while j < sorted.len() && sorted[j].0 == sorted[j - 1].0 + 1 {
                j += 1;
            }
            self.raw(format!("{} {}\n", sorted[i].0, j - i).as_bytes());
            for (_, entry) in &sorted[i..j] {
                let line = match *entry {
                    E::Free(next, generation) => format!("{next:010} {generation:05} f \n"),
                    E::Used(offset) => format!("{offset:010} 00000 n \n"),
                    E::UsedGen(offset, generation) => format!("{offset:010} {generation:05} n \n"),
                    E::Comp(..) => panic!("classic tables have no compressed entries"),
                };
                self.raw(line.as_bytes());
            }
            i = j;
        }
        self.raw(format!("trailer\n<< {trailer} >>\nstartxref\n{at}\n%%EOF\n").as_bytes());
        at
    }

    /// An xref stream object `number` (its own entry is added) and footer.
    pub fn xref_stream(&mut self, number: u32, entries: &[(u32, E)], dict: &str) -> usize {
        let at = self.at();
        let mut sorted = entries.to_vec();
        sorted.push((number, E::Used(at)));
        sorted.sort_by_key(|e| e.0);
        let mut index = Vec::new();
        let mut data = Vec::new();
        let mut i = 0;
        while i < sorted.len() {
            let mut j = i + 1;
            while j < sorted.len() && sorted[j].0 == sorted[j - 1].0 + 1 {
                j += 1;
            }
            index.push(format!("{} {}", sorted[i].0, j - i));
            i = j;
        }
        for (_, entry) in &sorted {
            let (kind, a, b) = match *entry {
                E::Free(next, generation) => (0u8, next as u32, generation),
                E::Used(offset) => (1, offset as u32, 0),
                E::UsedGen(offset, generation) => (1, offset as u32, generation),
                E::Comp(stream, index) => (2, stream, index as u16),
            };
            data.push(kind);
            data.extend(a.to_be_bytes());
            data.extend(b.to_be_bytes());
        }
        self.stream_obj(
            number,
            &format!("/Type /XRef /W [1 4 2] /Index [{}] {dict}", index.join(" ")),
            &data,
        );
        self.raw(format!("startxref\n{at}\n%%EOF\n").as_bytes());
        at
    }
}

impl Pdf {
    /// An unfiltered object stream `number` holding `members` in order.
    pub fn object_stream(&mut self, number: u32, members: &[(u32, &str)]) -> usize {
        let mut header = String::new();
        let mut data = String::new();
        for (object, body) in members {
            header.push_str(&format!("{object} {} ", data.len()));
            data.push_str(body);
            data.push('\n');
        }
        let first = header.len();
        let all = format!("{header}{data}");
        self.stream_obj(
            number,
            &format!("/Type /ObjStm /N {} /First {first}", members.len()),
            all.as_bytes(),
        )
    }
}

pub fn zero() -> (u32, E) {
    (0, E::Free(0, 65535))
}

/// A one-revision file: Catalog (1) with `catalog` added to its
/// dictionary, an empty page tree (2), `extra` objects from 3 on, and a
/// classic trailer with `trailer` added after `/Size` and `/Root`.
pub fn simple(catalog: &str, extra: &[&str], trailer: &str) -> Pdf {
    let mut pdf = Pdf::new();
    let mut entries = vec![zero()];
    entries.push((
        1,
        E::Used(pdf.obj(1, &format!("<< /Type /Catalog /Pages 2 0 R {catalog} >>"))),
    ));
    entries.push((
        2,
        E::Used(pdf.obj(2, "<< /Type /Pages /Kids [] /Count 0 >>")),
    ));
    for (i, body) in extra.iter().enumerate() {
        let number = u32::try_from(i).unwrap_or(u32::MAX).saturating_add(3);
        let at = if let Some(data) = body.strip_prefix("stream:") {
            pdf.stream_obj(number, "", data.as_bytes())
        } else {
            pdf.obj(number, body)
        };
        entries.push((number, E::Used(at)));
    }
    let size = entries.len();
    pdf.classic(&entries, &format!("/Size {size} /Root 1 0 R {trailer}"));
    pdf
}

/// The offset in the last `startxref` of `pdf`: the `/Prev` for an update.
pub fn last_xref_offset(pdf: &Pdf) -> usize {
    let text = String::from_utf8_lossy(&pdf.bytes);
    text.rfind("startxref\n")
        .and_then(|at| text.get(at + "startxref\n".len()..))
        .and_then(|rest| rest.lines().next())
        .and_then(|line| line.parse().ok())
        .unwrap_or(0)
}
