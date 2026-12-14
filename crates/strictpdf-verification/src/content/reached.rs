//! The content streams a viewer runs: page content, annotation appearances,
//! and what they invoke (Form XObjects painted with `Do`, tiling patterns
//! selected as colour, glyph procedures of Type 3 fonts text is shown with,
//! soft-mask groups set with `gs`), followed transitively.
//!
//! Discovery scans every content stream any resource dictionary names. A
//! stream nothing invokes is still part of the file, but TN0010 A010 asks
//! only for the low-level syntax of §6.1 there, and veraPDF does not look
//! inside it. Rules about what content *does* use this set.

use std::collections::{HashMap, HashSet};

use strictpdf_core::ObjRef;

use super::fonts::FontKey;
use super::paint::{Child, Gathered, StreamResources};

/// The non-page content streams reached from pages and appearances (with
/// image XObjects painted along the way, which are no content streams).
pub(super) fn streams(
    gathered: &Gathered<StreamResources>,
    appearances: &[(usize, ObjRef)],
    type3_glyphs: &HashMap<FontKey, Vec<ObjRef>>,
) -> HashSet<ObjRef> {
    let mut reached = HashSet::new();
    let mut pending: Vec<ObjRef> = appearances.iter().map(|(_, object)| *object).collect();
    let follow = |children: &[Child], pending: &mut Vec<ObjRef>| {
        for child in children {
            match child {
                Child::XObject(object) | Child::Pattern(object) | Child::SoftMask(object) => {
                    pending.push(*object);
                }
                Child::Type3(font) => {
                    pending.extend(type3_glyphs.get(font).into_iter().flatten().copied());
                }
            }
        }
    };
    let mut pages: Vec<_> = gathered.pages.iter().collect();
    pages.sort_unstable_by_key(|(index, _)| **index);
    for (_, found) in pages {
        follow(&found.children, &mut pending);
    }
    while let Some(object) = pending.pop() {
        // A stream that failed to scan is reached all the same; it just
        // has no children to follow. Images land here too, harmlessly.
        if reached.insert(object)
            && let Some(found) = gathered.streams.get(&object)
        {
            follow(&found.children, &mut pending);
        }
    }
    reached
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content::ContentContext;

    fn object(num: u32) -> ObjRef {
        ObjRef { num, generation: 0 }
    }

    fn stream(children: Vec<Child>) -> StreamResources {
        StreamResources {
            context: Some(ContentContext::Form),
            names: Vec::new(),
            children,
        }
    }

    #[test]
    fn only_invoked_streams_are_reached() {
        let mut gathered = Gathered::<StreamResources>::default();
        gathered.insert(
            &ContentContext::Page { index: 0 },
            object(1),
            stream(vec![Child::XObject(object(2)), Child::XObject(object(9))]),
        );
        // 2 paints 3; 4 is in resources but never painted; 9 is an image
        // (reached, but harmless: it is no content stream).
        gathered.insert(
            &ContentContext::Form,
            object(2),
            stream(vec![Child::XObject(object(3))]),
        );
        gathered.insert(&ContentContext::Form, object(3), stream(vec![]));
        gathered.insert(&ContentContext::Form, object(4), stream(vec![]));
        // An appearance stream that shows text in a Type 3 font.
        let font = FontKey::Object(object(7));
        gathered.insert(
            &ContentContext::Form,
            object(5),
            stream(vec![Child::Type3(font.clone())]),
        );
        gathered.insert(&ContentContext::Form, object(8), stream(vec![]));
        let glyphs = HashMap::from([(font, vec![object(8)])]);
        let reached = streams(&gathered, &[(0, object(5))], &glyphs);
        let mut reached: Vec<u32> = reached.into_iter().map(|o| o.num).collect();
        reached.sort_unstable();
        assert_eq!(reached, vec![2, 3, 5, 8, 9]);
    }
}
