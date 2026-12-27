//! `java.util.HashSet<BlockPos>` с тем же порядком обхода, что у Java.
//!
//! Порядок решает, в каком порядке фичи тратят случайные числа, поэтому
//! повторяется и то, что обычно не видно: корзина из девяти позиций при
//! таблице меньше 64 удваивает таблицу, а в большой становится красно-чёрным
//! деревом. Дерево держит корень первым в списке корзины и вставляет новые
//! узлы сразу за родителем — обход от этого меняется.

type Pos = [i32; 3];

/// Конец списка или пустая ссылка.
const NIL: u32 = u32::MAX;
const TREEIFY: usize = 8;
const UNTREEIFY: usize = 6;
const MIN_TREE_TABLE: usize = 64;

#[derive(Clone, Copy)]
struct Node {
    pos: Pos,
    hash: i32,
    next: u32,
    left: u32,
    right: u32,
    parent: u32,
    red: bool,
    /// Узел стоит в корзине-дереве.
    tree: bool,
}

#[derive(Clone)]
pub(super) struct JavaSet {
    nodes: Vec<Node>,
    table: Vec<u32>,
}

fn spread([x, y, z]: Pos) -> i32 {
    let h = y
        .wrapping_add(z.wrapping_mul(31))
        .wrapping_mul(31)
        .wrapping_add(x);
    h ^ ((h as u32) >> 16) as i32
}

impl JavaSet {
    pub(super) fn new() -> Self {
        Self {
            nodes: Vec::new(),
            table: vec![NIL; 16],
        }
    }

    fn at(&self, n: u32) -> &Node {
        &self.nodes[n as usize]
    }

    fn at_mut(&mut self, n: u32) -> &mut Node {
        &mut self.nodes[n as usize]
    }

    fn slot(&self, hash: i32) -> usize {
        hash as u32 as usize & (self.table.len() - 1)
    }

    /// Узлы корзины в порядке списка.
    fn bin(&self, head: u32) -> impl Iterator<Item = u32> {
        let mut n = head;
        std::iter::from_fn(move || {
            let cur = n;
            (cur != NIL).then(|| {
                n = self.at(cur).next;
                cur
            })
        })
    }

    pub(super) fn contains(&self, p: &Pos) -> bool {
        self.bin(self.table[self.slot(spread(*p))])
            .any(|n| self.at(n).pos == *p)
    }

    pub(super) fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = &Pos> {
        self.table
            .iter()
            .flat_map(|&head| self.bin(head))
            .map(|n| &self.at(n).pos)
    }

    /// `HashMap.putVal`.
    pub(super) fn insert(&mut self, pos: Pos) -> bool {
        let hash = spread(pos);
        let slot = self.slot(hash);
        let head = self.table[slot];
        let (mut len, mut tail) = (0, NIL);
        for n in self.bin(head) {
            if self.at(n).pos == pos {
                return false;
            }
            len += 1;
            tail = n;
        }
        let x = self.nodes.len() as u32;
        self.nodes.push(Node {
            pos,
            hash,
            next: NIL,
            left: NIL,
            right: NIL,
            parent: NIL,
            red: false,
            tree: false,
        });
        if head == NIL {
            self.table[slot] = x;
        } else if self.at(head).tree {
            self.put_tree(slot, x);
        } else {
            self.at_mut(tail).next = x;
            if len >= TREEIFY {
                if self.table.len() < MIN_TREE_TABLE {
                    self.resize();
                } else {
                    self.treeify(slot);
                }
            }
        }
        if self.nodes.len() > self.table.len() * 3 / 4 {
            self.resize();
        }
        true
    }

    /// `HashMap.resize`: корзина делится надвое с сохранением порядка.
    fn resize(&mut self) {
        let old = self.table.len();
        self.table.resize(old * 2, NIL);
        for slot in 0..old {
            let head = self.table[slot];
            if head == NIL || self.at(head).next == NIL {
                self.table[slot] = NIL;
                if head != NIL {
                    let to = self.slot(self.at(head).hash);
                    self.table[to] = head;
                }
                continue;
            }
            let was_tree = self.at(head).tree;
            let mut heads = [NIL; 2];
            let mut tails = [NIL; 2];
            let mut count = [0; 2];
            let mut n = head;
            while n != NIL {
                let next = self.at(n).next;
                let half = usize::from(self.at(n).hash as u32 as usize & old != 0);
                self.at_mut(n).next = NIL;
                if tails[half] == NIL {
                    heads[half] = n;
                } else {
                    self.at_mut(tails[half]).next = n;
                }
                tails[half] = n;
                count[half] += 1;
                n = next;
            }
            for half in 0..2 {
                let to = slot + half * old;
                self.table[to] = heads[half];
                if !was_tree || heads[half] == NIL {
                    continue;
                }
                if count[half] <= UNTREEIFY {
                    let mut n = heads[half];
                    while n != NIL {
                        self.at_mut(n).tree = false;
                        n = self.at(n).next;
                    }
                } else if heads[1 - half] != NIL {
                    // Корзина, ушедшая целиком, остаётся прежним деревом.
                    self.treeify(to);
                }
            }
        }
    }

    /// `TreeNode.treeify`: дерево из списка корзины.
    fn treeify(&mut self, slot: usize) {
        let mut root = NIL;
        let mut x = self.table[slot];
        while x != NIL {
            let next = self.at(x).next;
            let node = self.at_mut(x);
            (node.left, node.right, node.parent) = (NIL, NIL, NIL);
            (node.red, node.tree) = (false, true);
            root = if root == NIL {
                x
            } else {
                self.attach(root, x);
                self.balance(root, x)
            };
            x = next;
        }
        self.root_to_front(slot, root);
    }

    /// Подвешивает `x` листом; отдаёт родителя. Равные хеши у разных позиций
    /// Java разводит по `identityHashCode`, здесь они идут влево.
    fn attach(&mut self, root: u32, x: u32) -> u32 {
        let hash = self.at(x).hash;
        let mut p = root;
        loop {
            let left = self.at(p).hash >= hash;
            let child = if left {
                self.at(p).left
            } else {
                self.at(p).right
            };
            if child != NIL {
                p = child;
                continue;
            }
            if left {
                self.at_mut(p).left = x;
            } else {
                self.at_mut(p).right = x;
            }
            self.at_mut(x).parent = p;
            return p;
        }
    }

    /// `TreeNode.putTreeVal`: первый в списке корзины — всегда корень.
    fn put_tree(&mut self, slot: usize, x: u32) {
        let root = self.table[slot];
        let parent = self.attach(root, x);
        let next = self.at(parent).next;
        self.at_mut(parent).next = x;
        let node = self.at_mut(x);
        (node.next, node.tree) = (next, true);
        let root = self.balance(root, x);
        self.root_to_front(slot, root);
    }

    fn root_to_front(&mut self, slot: usize, root: u32) {
        let first = self.table[slot];
        if first == root {
            return;
        }
        let before = self.bin(first).find(|&n| self.at(n).next == root);
        if let Some(before) = before {
            self.at_mut(before).next = self.at(root).next;
        }
        self.at_mut(root).next = first;
        self.table[slot] = root;
    }

    /// `rotateLeft` (`left`) и `rotateRight`.
    fn rotate(&mut self, mut root: u32, p: u32, left: bool) -> u32 {
        if p == NIL {
            return root;
        }
        let up = if left {
            self.at(p).right
        } else {
            self.at(p).left
        };
        if up == NIL {
            return root;
        }
        let moved = if left {
            self.at(up).left
        } else {
            self.at(up).right
        };
        if left {
            self.at_mut(p).right = moved;
        } else {
            self.at_mut(p).left = moved;
        }
        if moved != NIL {
            self.at_mut(moved).parent = p;
        }
        let above = self.at(p).parent;
        self.at_mut(up).parent = above;
        if above == NIL {
            root = up;
            self.at_mut(up).red = false;
        } else if self.at(above).left == p {
            self.at_mut(above).left = up;
        } else {
            self.at_mut(above).right = up;
        }
        if left {
            self.at_mut(up).left = p;
        } else {
            self.at_mut(up).right = p;
        }
        self.at_mut(p).parent = up;
        root
    }

    /// `TreeNode.balanceInsertion`.
    fn balance(&mut self, mut root: u32, mut x: u32) -> u32 {
        self.at_mut(x).red = true;
        loop {
            let mut xp = self.at(x).parent;
            if xp == NIL {
                self.at_mut(x).red = false;
                return x;
            }
            let mut xpp = self.at(xp).parent;
            if !self.at(xp).red || xpp == NIL {
                return root;
            }
            let on_left = self.at(xpp).left == xp;
            let uncle = if on_left {
                self.at(xpp).right
            } else {
                self.at(xpp).left
            };
            if uncle != NIL && self.at(uncle).red {
                self.at_mut(uncle).red = false;
                self.at_mut(xp).red = false;
                self.at_mut(xpp).red = true;
                x = xpp;
                continue;
            }
            let inner = if on_left {
                self.at(xp).right
            } else {
                self.at(xp).left
            };
            if x == inner {
                x = xp;
                root = self.rotate(root, x, on_left);
                xp = self.at(x).parent;
                xpp = if xp == NIL { NIL } else { self.at(xp).parent };
            }
            if xp != NIL {
                self.at_mut(xp).red = false;
                if xpp != NIL {
                    self.at_mut(xpp).red = true;
                    root = self.rotate(root, xpp, !on_left);
                }
            }
        }
    }
}

impl FromIterator<Pos> for JavaSet {
    fn from_iter<T: IntoIterator<Item = Pos>>(iter: T) -> Self {
        let mut set = Self::new();
        for p in iter {
            set.insert(p);
        }
        set
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Порядок снят с `java.util.HashSet` Java 25: FNV-1a по координатам обхода.
    /// `bins` оставляет только позиции из первых корзин таблицы на 128: так
    /// корзины переполняются и становятся деревьями. Пятно уже 31 клетки: шире бывают равные
    /// хеши, а их Java разводит случайно.
    #[test]
    fn order_matches_java_with_tree_bins() {
        let mut trees = 0;
        for (n, h, bins, size, expected) in [
            (17u64, 8u64, 128, 289, 0xfbea_8ff5_71b5_73b1_u64),
            (20, 30, 33, 108, 0x2b2a_7df0_e572_a654),
            (31, 30, 3, 28, 0xca9e_8040_9156_a91f),
            (31, 30, 8, 71, 0x8ad7_28e8_5200_c108),
            (31, 30, 14, 101, 0x33d9_4eb2_8719_5cc7),
            (30, 12, 6, 46, 0x4f68_516f_2499_4194),
        ] {
            let mut s = n as i64;
            let mut set = JavaSet::new();
            for i in 0..n * n {
                s = s
                    .wrapping_mul(6_364_136_223_846_793_005)
                    .wrapping_add(1_442_695_040_888_963_407);
                let y = 60 + ((s as u64 >> 33) % h) as i32;
                let p = [1735 + (i / n) as i32, y, 266 + (i % n) as i32];
                if spread(p) & 127 < bins {
                    set.insert(p);
                }
            }
            let mut hash = 0xcbf2_9ce4_8422_2325_u64;
            for v in set.iter().flatten() {
                hash = (hash ^ u64::from(*v as u32)).wrapping_mul(0x100_0000_01b3);
            }
            assert_eq!(set.iter().count(), size, "{n}");
            assert_eq!(hash, expected, "{n}");
            trees += set
                .table
                .iter()
                .filter(|&&b| b != NIL && set.at(b).tree)
                .count();
        }
        assert_eq!(trees, 9);
    }
}
