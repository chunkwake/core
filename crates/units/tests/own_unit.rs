//! Вынесенное тело ведёт себя так же, как метод: приёмники, образцы в
//! параметрах, времена жизни, обобщения и вложенные `impl`.

use chunkwake_units::own_unit;

#[derive(Clone, Debug, PartialEq)]
struct Store {
    names: Vec<String>,
    hits: usize,
}

#[own_unit]
impl Store {
    const STEP: usize = 2;

    /// Крупный метод с `Self`, ранним выходом и изменяемым параметром.
    fn walk(&self, mut left: usize, (a, b): (usize, usize)) -> Option<usize> {
        let mut sum = Self::STEP * a + b;
        for name in &self.names {
            if left == 0 {
                return Some(sum);
            }
            left -= 1;
            sum += name.len();
            if name.is_empty() {
                None::<usize>?;
            }
        }
        match (left, sum) {
            (0, 0) => None,
            (0, _) => Some(sum + self.hits),
            (rest, _) => Some(
                sum + rest
                    * Self {
                        names: vec![],
                        hits: 3,
                    }
                    .hits,
            ),
        }
    }

    /// Ссылка в ответе живёт столько же, сколько `self`, а не `prefix`.
    fn find(&self, prefix: &str, skip: &[&str]) -> Option<&str> {
        for name in &self.names {
            if skip.contains(&name.as_str()) {
                continue;
            }
            if name.starts_with(prefix) && name.len() > prefix.len() {
                return Some(name.as_str());
            }
        }
        let fallback = self.names.iter().find(|name| name.contains(prefix));
        fallback
            .map(|name| name.as_str())
            .filter(|name| !name.is_empty() && !skip.is_empty())
    }

    /// `&mut self`, обобщённый параметр и вложенный тип со своим `self`.
    fn edit<T>(&mut self, values: impl IntoIterator<Item = T>) -> usize
    where
        T: Clone + Into<String>,
    {
        struct Counter(usize);
        impl Counter {
            fn add(&mut self) -> usize {
                self.0 += 1;
                self.0
            }
        }
        let mut counter = Counter(0);
        for value in values {
            let text: String = value.clone().into();
            if text.len() > 1 {
                self.names.push(text);
                self.hits += counter.add();
            } else if let Some(last) = self.names.last_mut() {
                last.push_str(&text);
            }
        }
        self.hits
    }

    /// Приёмник по значению.
    fn finish(mut self, suffix: &str) -> Self {
        for name in self.names.iter_mut() {
            if name.ends_with(suffix) {
                name.truncate(name.len() - suffix.len());
            } else {
                name.push_str(suffix);
            }
        }
        self.names.retain(|name| !name.is_empty() && name != suffix);
        self.hits =
            self.names.iter().map(|name| name.len()).sum::<usize>() + self.hits * Self::STEP;
        self
    }
}

#[test]
fn moved_bodies_keep_behaviour() {
    let mut store = Store {
        names: vec![],
        hits: 0,
    };
    assert_eq!(store.edit(["stone", "x", "dirt"]), 3);
    assert_eq!(store.names, ["stonex", "dirt"]);
    assert_eq!(store.walk(1, (1, 1)), Some(9));
    assert_eq!(store.walk(2, (1, 1)), Some(16));
    assert_eq!(store.walk(3, (0, 0)), Some(13));
    let found = {
        let prefix = String::from("di");
        store.find(&prefix, &["stonex"])
    };
    assert_eq!(found, Some("dirt"));
    let done = store.finish("x");
    assert_eq!(done.names, ["stone", "dirtx"]);
    assert_eq!(done.hits, 16);
}
