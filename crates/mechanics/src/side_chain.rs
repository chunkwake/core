//! Цепочка включённых полок (`SideChainPartBlock`): до трёх подряд с одним
//! `facing` работают как одна.

/// `SideChainPartBlock.getMaxChainLength` полки.
pub const MAX: i32 = 3;

/// `side_chain`: с какой стороны от блока соседи по цепочке. `Left` — левый
/// край: сосед справа.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Unconnected,
    Right,
    Center,
    Left,
}

#[chunkwake_units::own_unit]
impl Part {
    pub fn parse(name: &str) -> Self {
        match name {
            "right" => Self::Right,
            "center" => Self::Center,
            "left" => Self::Left,
            _ => Self::Unconnected,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Unconnected => "unconnected",
            Self::Right => "right",
            Self::Center => "center",
            Self::Left => "left",
        }
    }

    /// `isConnectionTowards`.
    fn towards(self, end: Self) -> bool {
        self == Self::Center || self == end
    }

    /// `whenConnectedToTheRight` и `whenDisconnectedFromTheRight`.
    fn right(self, joined: bool) -> Self {
        match (self, joined) {
            (Self::Unconnected | Self::Left, true) => Self::Left,
            (Self::Right | Self::Center, true) => Self::Center,
            (Self::Unconnected | Self::Left, false) => Self::Unconnected,
            (Self::Right | Self::Center, false) => Self::Right,
        }
    }

    /// `whenConnectedToTheLeft` и `whenDisconnectedFromTheLeft`.
    fn left(self, joined: bool) -> Self {
        match (self, joined) {
            (Self::Unconnected | Self::Right, true) => Self::Right,
            (Self::Center | Self::Left, true) => Self::Center,
            (Self::Unconnected | Self::Right, false) => Self::Unconnected,
            (Self::Center | Self::Left, false) => Self::Left,
        }
    }
}

/// `getAllBlocksConnectedTo`: шаги от своей клетки слева направо, своя — 0.
/// `at` — звено на таком шаге (минус — влево) или `None`, если соединиться
/// с блоком там нельзя.
pub fn chain(at: &dyn Fn(i32) -> Option<Part>) -> Vec<i32> {
    let mut out = vec![0];
    for (side, end) in [(-1, Part::Left), (1, Part::Right)] {
        for n in 1..MAX {
            let Some(part) = at(side * n) else { break };
            if part.towards(end) {
                out.push(side * n);
            }
            if part != Part::Center {
                break;
            }
        }
    }
    out.sort_unstable();
    out
}

/// `updateSelfAndNeighborsOnPoweringUp`: новые звенья соседа слева, соседа
/// справа и своё, в порядке правок.
pub fn power_up(at: &dyn Fn(i32) -> Option<Part>) -> Vec<(i32, Part)> {
    let mut out = Vec::new();
    let mut own = Part::Unconnected;
    let mut length = 1;
    for side in [-1, 1] {
        let Some(part) = at(side) else { continue };
        let existing = chain(&|n| at(side + n)).len() as i32;
        if length + existing > MAX {
            continue;
        }
        length += existing;
        if side < 0 {
            own = own.left(true);
            out.push((side, part.right(true)));
        } else {
            own = own.right(true);
            out.push((side, part.left(true)));
        }
    }
    out.push((0, own));
    out
}

/// `updateNeighborsAfterPoweringDown`: соседи отцепляются.
pub fn power_down(at: &dyn Fn(i32) -> Option<Part>) -> Vec<(i32, Part)> {
    let left = at(-1).map(|p| (-1, p.right(false)));
    let right = at(1).map(|p| (1, p.left(false)));
    left.into_iter().chain(right).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn apply(row: &mut BTreeMap<i32, Part>, me: i32, up: bool) {
        if up {
            row.insert(me, Part::Unconnected);
        } else {
            row.remove(&me);
        }
        let changes = {
            let at = |n: i32| row.get(&(me + n)).copied();
            if up { power_up(&at) } else { power_down(&at) }
        };
        for (n, part) in changes {
            row.insert(me + n, part);
        }
    }

    #[test]
    fn three_shelves_join_and_the_fourth_stays_alone() {
        let mut row = BTreeMap::new();
        apply(&mut row, 0, true);
        assert_eq!(row[&0], Part::Unconnected);
        apply(&mut row, 1, true);
        assert_eq!([row[&0], row[&1]], [Part::Left, Part::Right]);
        apply(&mut row, 2, true);
        let three = [Part::Left, Part::Center, Part::Right];
        assert_eq!([row[&0], row[&1], row[&2]], three);
        for me in 0..3 {
            let steps = chain(&|n| row.get(&(me + n)).copied());
            assert_eq!(steps, [-me, 1 - me, 2 - me]);
        }
        apply(&mut row, 3, true);
        assert_eq!(row[&3], Part::Unconnected);
        assert_eq!([row[&0], row[&1], row[&2]], three);
    }

    #[test]
    fn the_middle_shelf_joins_both_sides_and_leaves_them_apart() {
        let mut row = BTreeMap::new();
        for me in [0, 2, 1] {
            apply(&mut row, me, true);
        }
        assert_eq!(row[&1], Part::Center);
        apply(&mut row, 1, false);
        assert_eq!([row[&0], row[&2]], [Part::Unconnected; 2]);
        // Две пары не сходятся: вместе их было бы пять.
        let mut row = BTreeMap::new();
        for me in [0, 1, 3, 4, 2] {
            apply(&mut row, me, true);
        }
        assert_eq!(row[&2], Part::Right, "слева двое — трое, справа уже лишние");
        assert_eq!(row[&3], Part::Left);
    }
}
