//! The rows of a keyed children binding ([`BuildCx::bind_keyed_children`]).

use std::collections::{HashMap, HashSet};
use std::hash::Hash;

use super::BuildCx;
use super::dispose_on_unwind::DisposeOnUnwind;
use crate::element::ElementId;
use crate::reactive::{Scope, create_scope};

/// The rows built for the keys of one binding, each in its own scope.
pub(super) struct KeyedRows<K> {
    /// Owns the rows' scopes.
    scope: Scope,
    parent: ElementId,
    built: HashMap<K, (Scope, ElementId)>,
    /// The order last given to `parent`.
    shown: Vec<ElementId>,
}

impl<K: Eq + Hash + Clone> KeyedRows<K> {
    pub(super) fn new(scope: Scope, parent: ElementId) -> Self {
        KeyedRows {
            scope,
            parent,
            built: HashMap::new(),
            shown: Vec::new(),
        }
    }

    /// Makes `parent`'s children the rows of `keys`, in their order. Builds the new ones and
    /// disposes those whose key is gone. `build` is a trait object so that this is compiled once
    /// per key type and not per list.
    #[inline(never)]
    pub(super) fn follow(
        &mut self,
        cx: &mut BuildCx,
        keys: Vec<K>,
        build: &mut dyn FnMut(&mut BuildCx, &K) -> ElementId,
    ) {
        let mut wanted: HashSet<K> = HashSet::with_capacity(keys.len());
        let mut order = Vec::with_capacity(keys.len());
        for key in keys {
            if wanted.contains(&key) {
                continue;
            }
            order.push(self.row(cx, &key, build));
            wanted.insert(key);
        }
        let mut gone = Vec::new();
        self.built.retain(|key, &mut (scope, _)| {
            let keep = wanted.contains(key);
            if !keep {
                gone.push(scope);
            }
            keep
        });
        // The same rows in the same order: leave `parent` and its layout alone.
        if order != self.shown || !gone.is_empty() {
            // Detached before their scopes go, so removing them does not search `parent`.
            cx.set_children(self.parent, &order);
            self.shown = order;
        }
        for scope in gone {
            scope.dispose();
        }
    }

    /// The row of `key`, built when there is none or its scope is gone.
    fn row(
        &mut self,
        cx: &mut BuildCx,
        key: &K,
        build: &mut dyn FnMut(&mut BuildCx, &K) -> ElementId,
    ) -> ElementId {
        if let Some(&(scope, row)) = self.built.get(key)
            && scope.is_alive()
        {
            return row;
        }
        // If `build` panics, its half-built row goes, and the key is built again in the next run.
        let guard = DisposeOnUnwind(Some(create_scope(Some(self.scope))));
        let row = guard.scope().run(|| build(cx, key));
        self.built.insert(key.clone(), (guard.defuse(), row));
        row
    }
}
