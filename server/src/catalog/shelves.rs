//! Which catalog tags get a shelf of their own on the catalog page.

use std::collections::{HashMap, HashSet};

use uuid::Uuid;

use crate::tags::Tree;

/// The tags with the most books, counting those under tags below them, with how many. Once a tag
/// is picked, the tags above and below it are skipped, so the shelves don't repeat each other.
pub fn pick(tree: &Tree, tagged: &[(Uuid, Uuid)], most: usize) -> Vec<(Uuid, usize)> {
    let mut books: HashMap<Uuid, HashSet<Uuid>> = HashMap::new();
    for &(tag, book) in tagged {
        for above in tree.and_above(tag) {
            books.entry(above).or_default().insert(book);
        }
    }
    let size = |id: &Uuid| books.get(id).map_or(0, HashSet::len);
    let mut order: Vec<_> = tree.tags.iter().collect();
    order.sort_by_key(|tag| (std::cmp::Reverse(size(&tag.id)), tag.name.to_lowercase()));
    let mut picked = Vec::new();
    let mut taken = HashSet::new();
    for tag in order {
        // A shelf of one book is not worth having.
        if picked.len() == most || size(&tag.id) < 2 {
            break;
        }
        if taken.contains(&tag.id) {
            continue;
        }
        picked.push((tag.id, size(&tag.id)));
        taken.extend(tree.and_below(tag.id));
        taken.extend(tree.and_above(tag.id));
    }
    picked
}
