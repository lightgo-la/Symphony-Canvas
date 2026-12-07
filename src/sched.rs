//! Which nodes of a run may start now: a pure state machine over the run's order and each
//! node's inputs, with a limit on how many run at once. It knows nothing of models or
//! windows, so it can be tested on random graphs. The sub-canvas runner uses it.

use std::collections::{HashMap, HashSet};

pub struct Sched {
    /// The run's nodes in link order.
    order: Vec<usize>,
    /// Inputs of each node that are part of the run.
    deps: HashMap<usize, Vec<usize>>,
    started: HashSet<usize>,
    finished: HashSet<usize>,
    limit: usize,
    /// Group of each node (nodes linked to each other, see `groups`): with it, at most one
    /// node of a group runs at a time, while separate groups run side by side.
    group: Option<HashMap<usize, usize>>,
}

/// Splits a run into groups of nodes linked to each other, by links inside `order` either
/// way: each node maps to the first node of its group in `order`. Nodes with no link inside
/// the run are a group of their own.
pub fn groups(order: &[usize], deps: impl Fn(usize) -> Vec<usize>) -> HashMap<usize, usize> {
    let index: HashMap<usize, usize> = order.iter().enumerate().map(|(i, id)| (*id, i)).collect();
    let mut parent: Vec<usize> = (0..order.len()).collect();
    fn root(parent: &mut [usize], mut i: usize) -> usize {
        while parent[i] != i {
            parent[i] = parent[parent[i]];
            i = parent[i];
        }
        i
    }
    for (i, id) in order.iter().enumerate() {
        for d in deps(*id) {
            if let Some(&j) = index.get(&d) {
                let (a, b) = (root(&mut parent, i), root(&mut parent, j));
                // The earlier node stays the root, so a group is named by its first node.
                parent[a.max(b)] = a.min(b);
            }
        }
    }
    (0..order.len())
        .map(|i| (order[i], order[root(&mut parent, i)]))
        .collect()
}

impl Sched {
    /// `deps(id)` lists a node's inputs; those outside `order` are not waited for.
    pub fn new(order: &[usize], deps: impl Fn(usize) -> Vec<usize>, limit: usize) -> Self {
        let inside: HashSet<usize> = order.iter().copied().collect();
        let pos: HashMap<usize, usize> = order.iter().enumerate().map(|(i, id)| (*id, i)).collect();
        let raw: HashMap<usize, Vec<usize>> = order
            .iter()
            .map(|&id| {
                (
                    id,
                    deps(id)
                        .into_iter()
                        .filter(|d| inside.contains(d) && *d != id)
                        .collect(),
                )
            })
            .collect();
        // Two nodes linked both ways run as on the canvas: the later one (in run order)
        // waits for the earlier, which does not wait for it. Waiting both ways, a canvas
        // that ran fine on its own failed as a "loop" when used as a sub-canvas.
        let deps = raw
            .iter()
            .map(|(&id, ds)| {
                let kept = ds
                    .iter()
                    .copied()
                    .filter(|d| !(raw[d].contains(&id) && pos[d] > pos[&id]))
                    .collect();
                (id, kept)
            })
            .collect();
        Self {
            order: order.to_vec(),
            deps,
            started: HashSet::new(),
            finished: HashSet::new(),
            limit: limit.max(1),
            group: None,
        }
    }

    /// One node at a time in each group of linked nodes; separate groups at once (still
    /// within the limit).
    pub fn one_per_group(mut self) -> Self {
        self.group = Some(groups(&self.order, |id| self.deps[&id].clone()));
        self
    }

    pub fn running(&self) -> usize {
        self.started.len() - self.finished.len()
    }

    /// Nodes that may start now, in run order: not started, every input finished, and no
    /// more than the limit running.
    pub fn ready(&self) -> Vec<usize> {
        let room = self.limit.saturating_sub(self.running());
        let ready = self
            .order
            .iter()
            .copied()
            .filter(|id| !self.started.contains(id))
            .filter(|id| self.deps[id].iter().all(|d| self.finished.contains(d)));
        let Some(group) = &self.group else {
            return ready.take(room).collect();
        };
        let mut taken: HashSet<usize> = self
            .started
            .difference(&self.finished)
            .map(|id| group[id])
            .collect();
        ready
            .filter(|id| taken.insert(group[id]))
            .take(room)
            .collect()
    }

    pub fn start(&mut self, id: usize) {
        self.started.insert(id);
    }

    pub fn finish(&mut self, id: usize) {
        self.started.insert(id);
        self.finished.insert(id);
    }

    pub fn done(&self) -> bool {
        self.finished.len() == self.order.len()
    }

    /// Nothing runs, nothing can start, and nodes are left: their inputs wait on each
    /// other (a loop of links).
    pub fn stuck(&self) -> bool {
        !self.done() && self.running() == 0 && self.ready().is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// E6 (2026-11-25): a pair linked both ways runs in order, the later after the
    /// earlier, instead of both waiting forever; a longer loop is still stuck.
    #[test]
    fn a_pair_linked_both_ways_runs_in_order() {
        let links: HashMap<usize, Vec<usize>> = [(1, vec![2]), (2, vec![1]), (3, vec![2])].into();
        let mut s = Sched::new(&[1, 2, 3], |id| links[&id].clone(), 4);
        assert!(!s.stuck());
        assert_eq!(s.ready(), vec![1]);
        s.start(1);
        s.finish(1);
        assert_eq!(s.ready(), vec![2]);
        s.start(2);
        s.finish(2);
        assert_eq!(s.ready(), vec![3]);
        let ring: HashMap<usize, Vec<usize>> = [(1, vec![3]), (2, vec![1]), (3, vec![2])].into();
        assert!(Sched::new(&[1, 2, 3], |id| ring[&id].clone(), 4).stuck());
    }

    /// A small deterministic generator for random graphs.
    struct Lcg(u64);
    impl Lcg {
        fn next(&mut self, n: u64) -> u64 {
            self.0 = self
                .0
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (self.0 >> 33) % n.max(1)
        }
    }

    /// Random graphs, random limits, random finishing order: a node never starts before
    /// its inputs end, never more than the limit run, and every node ends.
    #[test]
    fn random_graphs_keep_order_limit_and_end() {
        let mut rng = Lcg(42);
        for _ in 0..300 {
            let n = 1 + rng.next(12) as usize;
            let mut inputs: HashMap<usize, Vec<usize>> = HashMap::new();
            for id in 0..n {
                let mut ins = Vec::new();
                for earlier in 0..id {
                    if rng.next(3) == 0 {
                        ins.push(earlier);
                    }
                }
                // Now and then an input from outside the run.
                if rng.next(5) == 0 {
                    ins.push(100 + id);
                }
                inputs.insert(id, ins);
            }
            let order: Vec<usize> = (0..n).collect();
            let limit = 1 + rng.next(4) as usize;
            let mut s = Sched::new(&order, |id| inputs[&id].clone(), limit);
            let mut running: Vec<usize> = Vec::new();
            let mut ended: Vec<usize> = Vec::new();
            let mut steps = 0;
            while !s.done() {
                steps += 1;
                assert!(steps < 1000, "no end");
                for id in s.ready() {
                    assert!(
                        inputs[&id]
                            .iter()
                            .filter(|d| **d < 100)
                            .all(|d| ended.contains(d)),
                        "{id} started before its inputs"
                    );
                    s.start(id);
                    running.push(id);
                }
                assert!(s.running() <= limit, "over the limit");
                assert!(!s.stuck(), "an acyclic graph never sticks");
                let pick = rng.next(running.len() as u64) as usize;
                let id = running.remove(pick);
                s.finish(id);
                ended.push(id);
            }
            assert_eq!(ended.len(), n);
        }
    }

    /// Random graphs again, one node at a time per group of linked nodes: no two nodes of a
    /// group run together, separate groups do run together, and every node ends.
    #[test]
    fn random_graphs_run_one_per_group() {
        let mut rng = Lcg(7);
        let mut side_by_side = 0;
        for _ in 0..300 {
            let n = 1 + rng.next(12) as usize;
            let mut inputs: HashMap<usize, Vec<usize>> = HashMap::new();
            for id in 0..n {
                let mut ins = Vec::new();
                for earlier in 0..id {
                    if rng.next(4) == 0 {
                        ins.push(earlier);
                    }
                }
                inputs.insert(id, ins);
            }
            let order: Vec<usize> = (0..n).collect();
            let limit = 1 + rng.next(4) as usize;
            let group = groups(&order, |id| inputs[&id].clone());
            for (id, ins) in &inputs {
                for d in ins {
                    assert_eq!(group[id], group[d], "linked nodes in one group");
                }
            }
            let mut s = Sched::new(&order, |id| inputs[&id].clone(), limit).one_per_group();
            let mut running: Vec<usize> = Vec::new();
            let mut ended: Vec<usize> = Vec::new();
            let mut steps = 0;
            while !s.done() {
                steps += 1;
                assert!(steps < 1000, "no end");
                for id in s.ready() {
                    assert!(inputs[&id].iter().all(|d| ended.contains(d)));
                    s.start(id);
                    running.push(id);
                }
                let mut seen = HashSet::new();
                for id in &running {
                    assert!(
                        seen.insert(group[id]),
                        "two of one group at once: {running:?}"
                    );
                }
                assert!(running.len() <= limit, "over the limit");
                // Every group with a ready node has one running, up to the limit.
                let idle: HashSet<usize> = order
                    .iter()
                    .filter(|id| !running.contains(id) && !ended.contains(id))
                    .filter(|id| inputs[id].iter().all(|d| ended.contains(d)))
                    .map(|id| group[id])
                    .filter(|g| !seen.contains(g))
                    .collect();
                assert!(
                    idle.is_empty() || running.len() == limit,
                    "a free group waits"
                );
                if running.len() > 1 {
                    side_by_side += 1;
                }
                let pick = rng.next(running.len() as u64) as usize;
                let id = running.remove(pick);
                s.finish(id);
                ended.push(id);
            }
            assert_eq!(ended.len(), n);
        }
        assert!(side_by_side > 0, "groups never ran together");
    }

    #[test]
    fn groups_follow_links_either_way() {
        // 1→2, 3→2: one group; 4 alone; 6→5 (an input later in the order).
        let order = [1, 2, 3, 4, 5, 6];
        let deps = |id: usize| match id {
            2 => vec![1, 3],
            5 => vec![6],
            _ => Vec::new(),
        };
        let g = groups(&order, deps);
        assert_eq!((g[&1], g[&2], g[&3]), (1, 1, 1));
        assert_eq!(g[&4], 4);
        assert_eq!((g[&5], g[&6]), (5, 5));
    }

    #[test]
    fn a_loop_of_links_is_stuck_not_endless() {
        // Three in a ring (a pair linked both ways is allowed, as on the canvas).
        let order = [1, 2, 3];
        let s = Sched::new(&order, |id| vec![if id == 1 { 3 } else { id - 1 }], 2);
        assert!(s.ready().is_empty());
        assert!(s.stuck());
    }

    #[test]
    fn limit_one_runs_in_order() {
        let order = [5, 3, 9];
        let mut s = Sched::new(&order, |_| Vec::new(), 1);
        let mut seen = Vec::new();
        while !s.done() {
            let r = s.ready();
            assert_eq!(r.len(), 1);
            seen.push(r[0]);
            s.start(r[0]);
            s.finish(r[0]);
        }
        assert_eq!(seen, vec![5, 3, 9]);
    }
}
