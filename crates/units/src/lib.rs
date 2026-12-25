//! `#[own_unit]` — генерация кода метода там, где он написан.
//!
//! rustc делит крейт на единицы генерации по модулям, но метод относит не к
//! своему модулю, а к модулю, где объявлен его тип. Все методы `PlayPlan` из
//! сотни файлов попадали поэтому в одну единицу, и правка любой строки
//! пересобирала их все: 105 с из 115.
//!
//! Обычная вложенная функция принадлежит модулю, где написана. Атрибут ставится
//! на блок `impl` и у каждого крупного метода выносит тело в такую функцию:
//!
//! ```ignore
//! fn tick(&self, dt: f64) -> bool { self.a(dt) }
//! // превращается в
//! fn tick(&self, dt: f64) -> bool {
//!     fn tick_body(__this: &PlayPlan, dt: f64) -> bool { __this.a(dt) }
//!     tick_body(self, dt)
//! }
//! ```
//!
//! Мелкие методы получают `#[inline]`: их копия попадает в каждую единицу, где
//! их зовут. Поведение, вызовы и видимость прежние. Не трогаются `async` (тело —
//! сопрограмма, она живёт там, где её опрашивают), `const`, `unsafe` и методы с
//! `#[inline]`.

use proc_macro::{Delimiter, Group, Ident, Punct, Spacing, Span, TokenStream, TokenTree};

/// Методы короче этого числа лексем не выносятся, а встраиваются.
const MIN_TOKENS: usize = 80;

/// Поставить на блок `impl Тип { … }` без параметров.
#[proc_macro_attribute]
pub fn own_unit(_args: TokenStream, input: TokenStream) -> TokenStream {
    let mut tokens: Vec<TokenTree> = input.into_iter().collect();
    let Some(TokenTree::Group(body)) = tokens.pop() else {
        return error("#[own_unit] ставится на блок impl");
    };
    let Some(at) = tokens.iter().position(|t| is_ident(t, "impl")) else {
        return error("#[own_unit] ставится на блок impl");
    };
    let owner = tokens[at + 1..].to_vec();
    if owner.iter().any(|t| is_punct(t, '<') || is_ident(t, "for")) {
        return error("#[own_unit] понимает только `impl Тип` без параметров и трейта");
    }
    let mut out = Vec::new();
    let mut item = Vec::new();
    for token in body.stream() {
        let end = match &token {
            TokenTree::Group(g) => g.delimiter() == Delimiter::Brace,
            t => is_punct(t, ';'),
        };
        item.push(token);
        if end {
            out.extend(method(std::mem::take(&mut item), &owner));
        }
    }
    out.extend(item);
    let mut group = Group::new(Delimiter::Brace, out.into_iter().collect());
    group.set_span(body.span());
    tokens.push(TokenTree::Group(group));
    tokens.into_iter().collect()
}

fn error(text: &str) -> TokenStream {
    format!("compile_error!({text:?});").parse().unwrap()
}

fn is_ident(t: &TokenTree, name: &str) -> bool {
    matches!(t, TokenTree::Ident(i) if i.to_string() == name)
}

fn is_punct(t: &TokenTree, c: char) -> bool {
    matches!(t, TokenTree::Punct(p) if p.as_char() == c)
}

fn punct(c: char) -> TokenTree {
    TokenTree::Punct(Punct::new(c, Spacing::Alone))
}

fn paren(tokens: Vec<TokenTree>) -> TokenTree {
    TokenTree::Group(Group::new(
        Delimiter::Parenthesis,
        tokens.into_iter().collect(),
    ))
}

/// Есть ли в `stream` хотя бы `left` лексем.
fn is_large(stream: TokenStream, left: &mut usize) -> bool {
    for token in stream {
        if *left == 0 {
            return true;
        }
        *left -= 1;
        if let TokenTree::Group(g) = token
            && is_large(g.stream(), left)
        {
            return true;
        }
    }
    *left == 0
}

/// Конец `<…>`, открытого в `start`; стрелка `->` скобку не закрывает.
fn angle_end(tokens: &[TokenTree], start: usize) -> usize {
    let mut depth = 0;
    for at in start..tokens.len() {
        if is_punct(&tokens[at], '<') {
            depth += 1;
        } else if is_punct(&tokens[at], '>') && !is_punct(&tokens[at - 1], '-') {
            depth -= 1;
            if depth == 0 {
                return at;
            }
        }
    }
    tokens.len()
}

/// Делит по запятым верхнего уровня.
fn split_commas(stream: TokenStream) -> Vec<Vec<TokenTree>> {
    let tokens: Vec<TokenTree> = stream.into_iter().collect();
    let (mut out, mut part, mut at) = (Vec::new(), Vec::new(), 0);
    while at < tokens.len() {
        if is_punct(&tokens[at], '<') {
            let end = angle_end(&tokens, at);
            part.extend_from_slice(&tokens[at..=end.min(tokens.len() - 1)]);
            at = end + 1;
            continue;
        }
        if is_punct(&tokens[at], ',') {
            out.push(std::mem::take(&mut part));
        } else {
            part.push(tokens[at].clone());
        }
        at += 1;
    }
    if !part.is_empty() {
        out.push(part);
    }
    out
}

/// Двоеточие между образцом и типом параметра (не `::`).
fn type_colon(tokens: &[TokenTree]) -> Option<usize> {
    (0..tokens.len()).find(|&at| {
        matches!(&tokens[at], TokenTree::Punct(p) if p.as_char() == ':' && p.spacing() == Spacing::Alone)
            && !(at > 0
                && matches!(&tokens[at - 1], TokenTree::Punct(p) if p.as_char() == ':' && p.spacing() == Spacing::Joint))
    })
}

/// `self` → `__this`, `Self` → тип. Вложенные `impl` живут со своими.
fn rename(stream: impl IntoIterator<Item = TokenTree>, owner: &[TokenTree]) -> Vec<TokenTree> {
    let mut out = Vec::new();
    let mut nested = false;
    let mut stream = stream.into_iter().peekable();
    while let Some(token) = stream.next() {
        match token {
            TokenTree::Ident(i) => match i.to_string().as_str() {
                // `self::модуль` — путь, а не приёмник.
                "self" if matches!(stream.peek(), Some(TokenTree::Punct(p)) if p.as_char() == ':' && p.spacing() == Spacing::Joint) =>
                {
                    out.push(TokenTree::Ident(i));
                }
                "self" => out.push(TokenTree::Ident(Ident::new("__this", i.span()))),
                "Self" => out.extend(owner.iter().cloned()),
                name => {
                    nested |= name == "impl";
                    out.push(TokenTree::Ident(i));
                }
            },
            TokenTree::Group(g) => {
                if nested && g.delimiter() == Delimiter::Brace {
                    nested = false;
                    out.push(TokenTree::Group(g));
                    continue;
                }
                let inner = rename(g.stream(), owner).into_iter().collect();
                let mut group = Group::new(g.delimiter(), inner);
                group.set_span(g.span());
                out.push(TokenTree::Group(group));
            }
            other => out.push(other),
        }
    }
    out
}

/// Дать имя пропущенным временам жизни (`&T`, `'_`): у метода они идут от
/// `self`, а у функции с несколькими ссылками неоднозначны.
fn name_lifetimes(tokens: Vec<TokenTree>, found: &mut bool) -> Vec<TokenTree> {
    let mut out: Vec<TokenTree> = Vec::new();
    let mut tokens = tokens.into_iter().peekable();
    while let Some(token) = tokens.next() {
        match token {
            t if is_punct(&t, '&') => {
                out.push(t);
                if !tokens.peek().is_some_and(|t| is_punct(t, '\'')) {
                    *found = true;
                    out.extend(lifetime());
                }
            }
            TokenTree::Ident(i)
                if i.to_string() == "_" && out.last().is_some_and(|t| is_punct(t, '\'')) =>
            {
                *found = true;
                out.push(TokenTree::Ident(Ident::new("this", i.span())));
            }
            TokenTree::Group(g) => {
                let inner = name_lifetimes(g.stream().into_iter().collect(), found);
                out.push(TokenTree::Group(Group::new(
                    g.delimiter(),
                    inner.into_iter().collect(),
                )));
            }
            t => out.push(t),
        }
    }
    out
}

/// `'this`.
fn lifetime() -> [TokenTree; 2] {
    [
        TokenTree::Punct(Punct::new('\'', Spacing::Joint)),
        TokenTree::Ident(Ident::new("this", Span::call_site())),
    ]
}

fn method(mut item: Vec<TokenTree>, owner: &[TokenTree]) -> Vec<TokenTree> {
    let Some(TokenTree::Group(body)) = item.last().cloned() else {
        return item;
    };
    // Атрибуты и видимость, затем сразу `fn`: иначе это не простой метод.
    let mut at = 0;
    let mut lints = Vec::new();
    while at + 1 < item.len() && is_punct(&item[at], '#') {
        if let TokenTree::Group(g) = &item[at + 1] {
            let first = g.stream().into_iter().next().map(|t| t.to_string());
            match first.as_deref() {
                Some("inline") => return item,
                Some("allow" | "expect") => lints.extend_from_slice(&item[at..at + 2]),
                _ => {}
            }
        }
        at += 2;
    }
    if is_ident(&item[at], "pub") {
        at += 1;
        if matches!(&item[at], TokenTree::Group(_)) {
            at += 1;
        }
    }
    if !is_ident(&item[at], "fn") {
        return item;
    }
    if !is_large(body.stream(), &mut { MIN_TOKENS }) {
        let mut out: Vec<TokenTree> = "#[inline]"
            .parse::<TokenStream>()
            .unwrap()
            .into_iter()
            .collect();
        out.extend(item);
        return out;
    }
    let TokenTree::Ident(name) = item[at + 1].clone() else {
        return item;
    };
    at += 2;
    let mut generics = Vec::new();
    if is_punct(&item[at], '<') {
        let end = angle_end(&item, at);
        generics = item[at + 1..end].to_vec();
        at = end + 1;
    }
    let TokenTree::Group(params) = item[at].clone() else {
        return item;
    };
    let tail = &item[at + 1..item.len() - 1];
    let split = tail
        .iter()
        .position(|t| is_ident(t, "where"))
        .unwrap_or(tail.len());

    let (mut outer, mut inner, mut call) = (Vec::new(), Vec::new(), Vec::new());
    let mut result = rename(tail[..split].iter().cloned(), owner);
    let mut named = false;
    for (index, param) in split_commas(params.stream()).into_iter().enumerate() {
        let colon = type_colon(&param);
        let (pattern, kind) = param.split_at(colon.unwrap_or(param.len()));
        if index == 0 && pattern.iter().any(|t| is_ident(t, "self")) {
            // Приёмник: `&'a mut self` → `__this: &'a mut Тип`.
            let own = pattern.len() - 1;
            let mutable = colon.is_some() || !is_punct(&pattern[0], '&');
            if mutable {
                inner.extend(pattern[..own].iter().cloned());
            }
            inner.push(TokenTree::Ident(Ident::new("__this", pattern[own].span())));
            if colon.is_some() {
                inner.extend(rename(kind.iter().cloned(), owner));
            } else {
                inner.push(punct(':'));
                if !mutable {
                    inner.push(pattern[0].clone());
                    if !is_punct(&pattern[1], '\'') {
                        result = name_lifetimes(result, &mut named);
                        if named {
                            inner.extend(lifetime());
                        }
                    }
                    inner.extend(pattern[1..own].iter().cloned());
                }
                inner.extend(owner.iter().cloned());
            }
            // `mut self` нужен только телу.
            outer.extend(
                param
                    .iter()
                    .filter(|t| colon.is_some() || !mutable || !is_ident(t, "mut"))
                    .cloned(),
            );
            call.push(pattern[own].clone());
        } else {
            let own = match pattern {
                [TokenTree::Ident(i)] => i.clone(),
                [m, TokenTree::Ident(i)] if is_ident(m, "mut") => i.clone(),
                _ => Ident::new(&format!("arg{index}"), Span::call_site()),
            };
            outer.push(TokenTree::Ident(own.clone()));
            outer.extend(kind.iter().cloned());
            inner.extend(pattern.iter().cloned());
            inner.extend(rename(kind.iter().cloned(), owner));
            call.push(TokenTree::Ident(own));
        }
        for list in [&mut outer, &mut inner, &mut call] {
            list.push(punct(','));
        }
    }

    let nested = Ident::new(&format!("{name}_body"), name.span());
    let mut code = lints;
    code.extend(
        "#[allow(clippy::too_many_arguments)]"
            .parse::<TokenStream>()
            .unwrap(),
    );
    code.push(TokenTree::Ident(Ident::new("fn", name.span())));
    code.push(TokenTree::Ident(nested.clone()));
    if named || !generics.is_empty() {
        code.push(punct('<'));
        if named {
            code.extend(lifetime());
            code.push(punct(','));
        }
        code.extend(rename(generics, owner));
        code.push(punct('>'));
    }
    code.push(paren(inner));
    code.extend(result);
    code.extend(rename(tail[split..].iter().cloned(), owner));
    let mut inside = Group::new(
        Delimiter::Brace,
        rename(body.stream(), owner).into_iter().collect(),
    );
    inside.set_span(body.span());
    code.push(TokenTree::Group(inside));
    code.push(TokenTree::Ident(nested));
    code.push(paren(call));

    item.pop();
    item[at] = paren(outer);
    let mut group = Group::new(Delimiter::Brace, code.into_iter().collect());
    group.set_span(body.span());
    item.push(TokenTree::Group(group));
    item
}
