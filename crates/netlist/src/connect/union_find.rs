// SPDX-License-Identifier: GPL-3.0-or-later
//! Iterative, bounds-checked Disjoint Set Union (Union-Find) with path halving
//! and deterministic union-by-rank.

/// Index-based Disjoint Set Union (Union-Find) over `0..len`.
///
/// Uses `Vec<usize>` and `Vec<u8>` with `.get()` / `.get_mut()` bounds checking
/// instead of raw indexing or pointer graphs, keeping it `wasm32`-clean and
/// panic-free under `#![deny(clippy::unwrap_used, clippy::panic)]`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DisjointSet {
    parent: Vec<usize>,
    rank: Vec<u8>,
}

impl DisjointSet {
    /// Create `len` disjoint singleton sets `{0}, {1}, ..., {len - 1}`.
    #[must_use]
    pub fn new(len: usize) -> Self {
        Self {
            parent: (0..len).collect(),
            rank: vec![0; len],
        }
    }

    /// Number of elements tracked by this disjoint set.
    #[must_use]
    pub fn len(&self) -> usize {
        self.parent.len()
    }

    /// Return `true` when there are zero elements.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.parent.is_empty()
    }

    /// Append a new singleton element and return its assigned index.
    pub fn push(&mut self) -> usize {
        let id = self.parent.len();
        self.parent.push(id);
        self.rank.push(0);
        id
    }

    /// Find the canonical representative root of `x` using iterative path halving.
    ///
    /// Returns `None` if `x` is out of bounds.
    pub fn find(&mut self, x: usize) -> Option<usize> {
        let mut curr = x;
        loop {
            let p = *self.parent.get(curr)?;
            if p == curr {
                return Some(curr);
            }
            let gp = *self.parent.get(p)?;
            if gp != p
                && let Some(slot) = self.parent.get_mut(curr)
            {
                *slot = gp;
            }
            curr = p;
        }
    }

    /// Merge the sets containing `a` and `b` using union-by-rank.
    ///
    /// On equal ranks, the smaller root index becomes the canonical parent for
    /// deterministic behavior. Returns `None` if either index is out of bounds.
    pub fn union(&mut self, a: usize, b: usize) -> Option<usize> {
        let ra = self.find(a)?;
        let rb = self.find(b)?;
        if ra == rb {
            return Some(ra);
        }

        let rank_a = *self.rank.get(ra)?;
        let rank_b = *self.rank.get(rb)?;

        if rank_a < rank_b {
            if let Some(slot) = self.parent.get_mut(ra) {
                *slot = rb;
            }
            Some(rb)
        } else if rank_a > rank_b {
            if let Some(slot) = self.parent.get_mut(rb) {
                *slot = ra;
            }
            Some(ra)
        } else {
            let (root, child) = if ra < rb { (ra, rb) } else { (rb, ra) };
            if let Some(slot) = self.parent.get_mut(child) {
                *slot = root;
            }
            if let Some(r) = self.rank.get_mut(root) {
                *r = r.saturating_add(1);
            }
            Some(root)
        }
    }

    /// Return `true` when `a` and `b` are valid indices in the same set.
    pub fn connected(&mut self, a: usize, b: usize) -> bool {
        matches!((self.find(a), self.find(b)), (Some(ra), Some(rb)) if ra == rb)
    }
}
