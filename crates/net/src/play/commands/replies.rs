//! Ответы одной строки, когда команду выполнили несколько источников.
//!
//! Обработчик отдаёт один [`Outcome`], а `/execute as @a run …` печатает по
//! ответу на каждого. Последний ответ возвращается обычным путём, прежние ждут
//! здесь: их забирает тот, кто показывает ответ — чат, консоль или RCON.

use std::cell::RefCell;

use super::dispatch::Outcome;

thread_local! {
    static EARLIER: RefCell<Vec<Outcome>> = const { RefCell::new(Vec::new()) };
}

/// Последний ответ; остальные — в очередь.
pub(super) fn keep_last(mut outcomes: Vec<Outcome>) -> Outcome {
    outcomes.retain(|outcome| !matches!(outcome, Outcome::Silent));
    let last = outcomes.pop().unwrap_or(Outcome::Silent);
    if !outcomes.is_empty() {
        EARLIER.with(|queue| queue.borrow_mut().append(&mut outcomes));
    }
    last
}

/// Сколько ответов ждёт: точка для [`forget_after`].
pub(super) fn mark() -> usize {
    EARLIER.with(|queue| queue.borrow().len())
}

/// Забыть всё, что ответили после `mark`: строки функций молчат.
pub(super) fn forget_after(mark: usize) {
    EARLIER.with(|queue| queue.borrow_mut().truncate(mark));
}

/// Ответы, данные раньше последнего.
pub(crate) fn take() -> Vec<Outcome> {
    EARLIER.with(|queue| std::mem::take(&mut *queue.borrow_mut()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn earlier_replies_wait_in_order() {
        let list = vec![
            Outcome::text("a"),
            Outcome::Silent,
            Outcome::text("b"),
            Outcome::text("c"),
        ];
        let shown = |outcome: &Outcome| match outcome {
            Outcome::Feedback(value) => value["text"].as_str().unwrap().to_owned(),
            _ => String::new(),
        };
        assert_eq!(shown(&keep_last(list)), "c");
        let earlier: Vec<String> = take().iter().map(shown).collect();
        assert_eq!(earlier, ["a", "b"]);
        assert!(take().is_empty());
        assert!(matches!(keep_last(Vec::new()), Outcome::Silent));
    }
}
