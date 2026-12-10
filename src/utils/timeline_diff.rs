//! Applying the SDK's timeline diffs to a plain `Vec` (room timelines, the feed).

use eyeball_im::VectorDiff;

/// Applies `diff` to `items`; an out-of-range index never panics (an insert
/// lands at the end, a set or remove is skipped).
pub fn apply_diff<T: Clone>(items: &mut Vec<T>, diff: VectorDiff<T>) {
    match diff {
        VectorDiff::Append { values } => items.extend(values),
        VectorDiff::Clear => items.clear(),
        VectorDiff::PushFront { value } => items.insert(0, value),
        VectorDiff::PushBack { value } => items.push(value),
        VectorDiff::PopFront => {
            if !items.is_empty() {
                items.remove(0);
            }
        }
        VectorDiff::PopBack => {
            items.pop();
        }
        VectorDiff::Insert { index, value } => items.insert(index.min(items.len()), value),
        VectorDiff::Set { index, value } => {
            if index < items.len() {
                items[index] = value;
            }
        }
        VectorDiff::Remove { index } => {
            if index < items.len() {
                items.remove(index);
            }
        }
        VectorDiff::Truncate { length } => items.truncate(length),
        VectorDiff::Reset { values } => {
            items.clear();
            items.extend(values);
        }
    }
}
