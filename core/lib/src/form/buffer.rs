use std::ops::{Index, RangeFrom, RangeTo};

use parking_lot::Mutex;

/// A type that can be shared in a [`SharedStack`].
///
/// # Safety
///
/// A reference to the dereference target must remain valid at the same address
/// when the owner is moved, until the owner is mutated or dropped.
pub unsafe trait Shareable: std::ops::Deref + Sync + Send + 'static {
    /// The current length of the owned shareable.
    fn len(&self) -> usize;
}

unsafe impl Shareable for String {
    fn len(&self) -> usize { self.len() }
}

unsafe impl<T: Send + Sync + 'static> Shareable for Vec<T> {
    fn len(&self) -> usize { self.len() }
}

/// An append-only stack whose elements' dereference targets can be borrowed
/// across concurrent pushes.
pub struct SharedStack<T: Shareable> {
    stack: Mutex<Vec<T>>,
}

impl<T: Shareable> SharedStack<T>
    where T::Target: Index<RangeFrom<usize>, Output = T::Target>
                     + Index<RangeTo<usize>, Output = T::Target>
{
    /// Creates a new stack.
    pub fn new() -> Self {
        SharedStack {
            stack: Mutex::new(Vec::new()),
        }
    }

    /// Pushes a value and returns a reference to its dereference target.
    pub(crate) fn push<S: Into<T>>(&self, string: S) -> &T::Target {
        let string = string.into();
        let mut stack = self.stack.lock();
        stack.push(string);
        let target: *const T::Target = T::deref(stack.last().expect("push() => non-empty"));

        // SAFETY: We dereference the owner under the lock, before another
        // push can move it. `Shareable` guarantees the target stays put even
        // when the vector reallocates. No pushed owner is modified or removed,
        // and the returned reference borrows the stack for its lifetime.
        unsafe { &*target }
    }

    /// Just like `push` but `string` must already be the owned `T`.
    pub fn push_owned(&self, string: T) -> &T::Target {
        self.push(string)
    }

    /// Pushes the string `S` onto the stack which is assumed to internally
    /// contain two strings with the first string being of length `n`. Returns
    /// references to the two strings on the stack.
    ///
    /// # Panics
    ///
    /// Panics if `string.len() < len`.
    pub(crate) fn push_split<S: Into<T>>(&self, string: S, n: usize) -> (&T::Target, &T::Target) {
        let buffered = self.push(string);
        let a = &buffered[..n];
        let b = &buffered[n..];
        (a, b)
    }

    /// Pushes the strings `a` and `b` onto the stack without allocating for
    /// both strings. Returns references to the two strings on the stack.
    pub(crate) fn push_two<V>(&self, a: V, b: V) -> (&T::Target, &T::Target)
        where T: From<V> + Extend<V>,
    {
        let mut value = T::from(a);
        let split_len = value.len();
        value.extend(Some(b));
        self.push_split(value, split_len)
    }
}

#[cfg(test)]
mod tests {
    use super::SharedStack;

    // Run under Miri to detect data races on the stack's internal buffer.
    #[test]
    fn concurrent_push() {
        let stack: SharedStack<String> = SharedStack::new();
        std::thread::scope(|s| {
            for t in 0..3 {
                let stack = &stack;
                s.spawn(move || for i in 0..12 {
                    let string = format!("t{t}-{i}");
                    assert_eq!(stack.push_owned(string.clone()), string);
                });
            }
        });
    }

    #[test]
    fn references_outlive_pushes() {
        let stack: SharedStack<String> = SharedStack::new();
        let first = stack.push("first");
        let (a, b) = stack.push_split("ab", 1);
        let (c, d) = stack.push_two("c", "");
        let pushed: Vec<_> = (0..256).map(|i| stack.push(i.to_string())).collect();

        assert_eq!((first, a, b, c, d), ("first", "a", "b", "c", ""));
        for (i, string) in pushed.iter().enumerate() {
            assert_eq!(*string, i.to_string());
        }

        let stack: SharedStack<Vec<()>> = SharedStack::new();
        let first = stack.push(vec![(); 3]);
        let pushed: Vec<_> = (0..256).map(|i| stack.push(vec![(); i])).collect();
        assert_eq!(first.len(), 3);
        assert!(pushed.iter().enumerate().all(|(i, units)| units.len() == i));
    }
}
