//! i18n-audit 用的 TypeScript 词法扫描：JS 版用 TypeScript 编译器 API（`ts.createSourceFile` + 遍历 AST）
//! 取三样东西，这里在词法层面取同样的三样：
//!   1. 全部字符串字面量与无替换模板字面量（`StringLiteral` / `NoSubstitutionTemplateLiteral`，含类型位置、
//!      对象键、import 路径；注释里的不算）的值（转义已还原）；
//!   2. 调用表达式 `name(…)` / `x.name(…)` / `x?.name(…)` / `name?.(…)`（`new` 表达式不算），
//!      被调方的形态（标识符 / 接收者是名字含 i18n 的单个标识符的属性访问 / 其它属性访问）；
//!   3. 调用的第一个实参恰为字符串字面量（取值）或模板表达式（取头部文本）时的那段文本。
//!
//! 难点是 `/` 的歧义（除号还是正则）：TS 解析器按语法上下文重扫，这里按前一个记号判断
//! （`)` 之后看配对的 `(` 前是不是 `if` / `while` / `for` / `with`；`}` 之后按语句开头算正则）。
//! 模板字面量的 `${ … }` 用花括号栈配对。调用按 AST 前序（被调表达式起点升序、外层先于内层）排序，
//! 与 JS 版 `ts.forEachChild` 的访问顺序一致。

use crate::util;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Ident,
    Punct,
    /// 字符串字面量（值已还原转义）。
    Str,
    /// 无替换模板字面量。
    Template,
    /// 模板头 `` `…${ ``。
    Head,
    /// 模板中段 `}…${`。
    Middle,
    /// 模板尾 `` }…` ``。
    Tail,
    Num,
    Regex,
}

#[derive(Clone, Debug)]
pub(super) struct Tok {
    pub(super) kind: Kind,
    pub(super) text: String,
}

/// 多字符标点（最长匹配）；`/`、`/=` 另行处理（要先判正则）。
const PUNCTS: [&str; 32] = [
    ">>>=", "...", "===", "!==", "**=", "<<=", ">>=", ">>>", "&&=", "||=", "??=", "=>", "==", "!=",
    "<=", ">=", "&&", "||", "??", "?.", "++", "--", "+=", "-=", "*=", "%=", "&=", "|=", "^=", "<<",
    ">>", "**",
];

fn is_ident_start(c: char) -> bool {
    c == '$' || c == '_' || c.is_alphabetic()
}

fn is_ident_part(c: char) -> bool {
    is_ident_start(c) || c.is_alphanumeric() || c == '\u{200C}' || c == '\u{200D}'
}

/// 这些关键字之后的 `/` 开始正则。
fn is_regex_prefix_keyword(word: &str) -> bool {
    matches!(
        word,
        "return"
            | "typeof"
            | "instanceof"
            | "in"
            | "of"
            | "new"
            | "delete"
            | "void"
            | "throw"
            | "case"
            | "do"
            | "else"
            | "yield"
            | "await"
    )
}

fn parse_hex(digits: &str) -> Option<u32> {
    if digits.is_empty() || !digits.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(digits, 16).ok()
}

struct Lexer {
    s: Vec<char>,
    i: usize,
    toks: Vec<Tok>,
    /// 每个未闭合的 `{`：true = 模板替换 `${` 开的。
    braces: Vec<bool>,
    /// 每个未闭合的 `(`：true = 紧跟在 `if` / `while` / `for` / `with` 之后。
    parens: Vec<bool>,
    /// 最近一个 `)` 闭合的是不是上面那种控制语句的条件。
    last_paren_control: bool,
}

pub(super) fn tokenize(src: &str) -> Vec<Tok> {
    let mut lx = Lexer {
        s: src.chars().collect(),
        i: 0,
        toks: Vec::new(),
        braces: Vec::new(),
        parens: Vec::new(),
        last_paren_control: false,
    };
    if lx.s.starts_with(&['#', '!']) {
        lx.skip_line_comment();
    }
    while lx.i < lx.s.len() {
        lx.step();
    }
    lx.toks
}

impl Lexer {
    fn at(&self, k: usize) -> Option<char> {
        self.s.get(k).copied()
    }

    fn push(&mut self, kind: Kind, text: String) {
        self.toks.push(Tok { kind, text });
    }

    fn step(&mut self) {
        let c = self.s[self.i];
        let next = self.at(self.i + 1);
        if c.is_whitespace() || c == '\u{FEFF}' {
            self.i += 1;
        } else if c == '/' && next == Some('/') {
            self.skip_line_comment();
        } else if c == '/' && next == Some('*') {
            self.skip_block_comment();
        } else if c == '\'' || c == '"' {
            self.string(c);
        } else if c == '`' {
            self.template(self.i + 1, true);
        } else if c == '}' && self.braces.last() == Some(&true) {
            self.braces.pop();
            self.template(self.i + 1, false);
        } else if c == '/' {
            self.slash();
        } else if c.is_ascii_digit() || (c == '.' && next.is_some_and(|d| d.is_ascii_digit())) {
            self.number();
        } else if is_ident_start(c) {
            self.ident(self.i);
        } else if c == '#' && next.is_some_and(is_ident_start) {
            self.ident(self.i + 1);
        } else {
            self.punct();
        }
    }

    fn skip_line_comment(&mut self) {
        while self
            .at(self.i)
            .is_some_and(|c| !util::is_js_line_terminator(c))
        {
            self.i += 1;
        }
    }

    fn skip_block_comment(&mut self) {
        let mut j = self.i + 2;
        while j < self.s.len() && !(self.s[j] == '*' && self.at(j + 1) == Some('/')) {
            j += 1;
        }
        self.i = (j + 2).min(self.s.len());
    }

    /// 标识符（`start` 之前若有 `#` 一并算进去：私有名 `#x`）。
    fn ident(&mut self, start: usize) {
        let mut j = start + 1;
        while self.at(j).is_some_and(is_ident_part) {
            j += 1;
        }
        let text: String = self.s[self.i..j].iter().collect();
        self.push(Kind::Ident, text);
        self.i = j;
    }

    fn skip_digits(&self, mut j: usize, hex: bool) -> usize {
        while self
            .at(j)
            .is_some_and(|c| c == '_' || (hex && c.is_ascii_hexdigit()) || c.is_ascii_digit())
        {
            j += 1;
        }
        j
    }

    fn number(&mut self) {
        let mut j = self.i;
        let radix = self.s[j] == '0'
            && self
                .at(j + 1)
                .is_some_and(|c| matches!(c, 'x' | 'X' | 'o' | 'O' | 'b' | 'B'));
        if radix {
            j = self.skip_digits(j + 2, true);
        } else {
            j = self.skip_digits(j, false);
            if self.at(j) == Some('.') {
                j = self.skip_digits(j + 1, false);
            }
            if self.at(j).is_some_and(|c| c == 'e' || c == 'E') {
                let k = if self.at(j + 1).is_some_and(|c| c == '+' || c == '-') {
                    j + 2
                } else {
                    j + 1
                };
                if self.at(k).is_some_and(|c| c.is_ascii_digit()) {
                    j = self.skip_digits(k, false);
                }
            }
        }
        if self.at(j) == Some('n') {
            j += 1;
        }
        self.push(Kind::Num, String::new());
        self.i = j;
    }

    fn prev_is_control_keyword(&self) -> bool {
        self.toks.last().is_some_and(|t| {
            t.kind == Kind::Ident && matches!(t.text.as_str(), "if" | "while" | "for" | "with")
        })
    }

    fn punct(&mut self) {
        let rest = &self.s[self.i..];
        let mut text = PUNCTS
            .iter()
            .find(|p| rest.len() >= p.len() && p.chars().zip(rest).all(|(a, &b)| a == b))
            .map_or_else(|| self.s[self.i].to_string(), |p| (*p).to_string());
        // `a?.5:1` 是三元，不是可选链
        if text == "?." && self.at(self.i + 2).is_some_and(|c| c.is_ascii_digit()) {
            text = "?".to_string();
        }
        match text.as_str() {
            "(" => {
                let control = self.prev_is_control_keyword();
                self.parens.push(control);
            }
            ")" => self.last_paren_control = self.parens.pop().unwrap_or(false),
            "{" => self.braces.push(false),
            "}" => {
                self.braces.pop();
            }
            _ => {}
        }
        self.i += text.chars().count();
        self.push(Kind::Punct, text);
    }

    /// 前一个记号之后的 `/` 是否开始正则。
    fn regex_allowed(&self) -> bool {
        let Some(t) = self.toks.last() else {
            return true;
        };
        match t.kind {
            Kind::Num | Kind::Str | Kind::Template | Kind::Tail | Kind::Regex => false,
            Kind::Head | Kind::Middle => true,
            Kind::Ident => is_regex_prefix_keyword(&t.text),
            Kind::Punct => match t.text.as_str() {
                ")" => self.last_paren_control,
                "]" | "++" | "--" => false,
                _ => true,
            },
        }
    }

    /// 从 `self.i`（`/`）起扫一个正则字面量，返回其后一位；同一行内没收尾返回 None（按除号处理）。
    fn scan_regex(&self) -> Option<usize> {
        let mut j = self.i + 1;
        let mut in_class = false;
        loop {
            let c = self.at(j)?;
            if util::is_js_line_terminator(c) {
                return None;
            }
            if c == '\\' {
                if self.at(j + 1).is_none_or(util::is_js_line_terminator) {
                    return None;
                }
                j += 2;
                continue;
            }
            match (in_class, c) {
                (true, ']') => in_class = false,
                (false, '[') => in_class = true,
                (false, '/') => break,
                _ => {}
            }
            j += 1;
        }
        j += 1;
        while self.at(j).is_some_and(is_ident_part) {
            j += 1;
        }
        Some(j)
    }

    fn slash(&mut self) {
        let regex_end = if self.regex_allowed() {
            self.scan_regex()
        } else {
            None
        };
        if let Some(end) = regex_end {
            self.push(Kind::Regex, String::new());
            self.i = end;
            return;
        }
        let text = if self.at(self.i + 1) == Some('=') {
            "/="
        } else {
            "/"
        };
        self.i += text.len();
        self.push(Kind::Punct, text.to_string());
    }

    fn string(&mut self, quote: char) {
        let mut j = self.i + 1;
        let mut out = String::new();
        while let Some(c) = self.at(j) {
            if c == quote {
                j += 1;
                break;
            }
            if c == '\\' {
                j = self.escape(j, &mut out);
                continue;
            }
            if util::is_js_line_terminator(c) {
                // 未闭合：TS 在换行处结束这个字符串
                break;
            }
            out.push(c);
            j += 1;
        }
        self.push(Kind::Str, out);
        self.i = j;
    }

    /// 模板的一段：`head` 为真时从开头的反引号之后起，否则从闭合替换的 `}` 之后起。
    fn template(&mut self, from: usize, head: bool) {
        let mut j = from;
        let mut out = String::new();
        loop {
            let Some(c) = self.at(j) else {
                self.push(if head { Kind::Template } else { Kind::Tail }, out);
                self.i = j;
                return;
            };
            if c == '`' {
                self.push(if head { Kind::Template } else { Kind::Tail }, out);
                self.i = j + 1;
                return;
            }
            if c == '$' && self.at(j + 1) == Some('{') {
                self.push(if head { Kind::Head } else { Kind::Middle }, out);
                self.braces.push(true);
                self.i = j + 2;
                return;
            }
            if c == '\\' {
                j = self.escape(j, &mut out);
                continue;
            }
            if c == '\r' {
                // 模板的 cooked 值里 CRLF / CR 归一成 LF
                out.push('\n');
                j += if self.at(j + 1) == Some('\n') { 2 } else { 1 };
                continue;
            }
            out.push(c);
            j += 1;
        }
    }

    /// `j` 处是反斜杠：把转义还原进 `out`，返回转义之后的位置。
    fn escape(&self, j: usize, out: &mut String) -> usize {
        let Some(c) = self.at(j + 1) else {
            return j + 1;
        };
        match c {
            'n' => out.push('\n'),
            't' => out.push('\t'),
            'r' => out.push('\r'),
            'b' => out.push('\u{8}'),
            'f' => out.push('\u{C}'),
            'v' => out.push('\u{B}'),
            '\r' => {
                // 续行：`\` + CRLF / CR 不产生字符
                return if self.at(j + 2) == Some('\n') {
                    j + 3
                } else {
                    j + 2
                };
            }
            '\n' | '\u{2028}' | '\u{2029}' => return j + 2,
            'x' => return self.hex_escape(j, out),
            'u' => return self.unicode_escape(j, out),
            '0'..='7' => return self.octal_escape(j, out),
            other => out.push(other),
        }
        j + 2
    }

    fn hex_escape(&self, j: usize, out: &mut String) -> usize {
        let digits: String = (j + 2..j + 4).filter_map(|k| self.at(k)).collect();
        let ch = if digits.chars().count() == 2 {
            parse_hex(&digits).and_then(char::from_u32)
        } else {
            None
        };
        match ch {
            Some(ch) => {
                out.push(ch);
                j + 4
            }
            None => {
                out.push('x');
                j + 2
            }
        }
    }

    fn hex4(&self, k: usize) -> Option<u32> {
        let digits: String = (k..k + 4).filter_map(|p| self.at(p)).collect();
        if digits.chars().count() == 4 {
            parse_hex(&digits)
        } else {
            None
        }
    }

    fn unicode_escape(&self, j: usize, out: &mut String) -> usize {
        if self.at(j + 2) == Some('{') {
            let mut k = j + 3;
            let mut digits = String::new();
            while let Some(c) = self.at(k) {
                if c == '}' {
                    break;
                }
                digits.push(c);
                k += 1;
            }
            let closed = self.at(k) == Some('}');
            return match parse_hex(&digits).and_then(char::from_u32) {
                Some(ch) if closed => {
                    out.push(ch);
                    k + 1
                }
                _ => {
                    out.push('u');
                    j + 2
                }
            };
        }
        let Some(code) = self.hex4(j + 2) else {
            out.push('u');
            return j + 2;
        };
        let pair = (0xD800..0xDC00).contains(&code)
            && self.at(j + 6) == Some('\\')
            && self.at(j + 7) == Some('u');
        let low = if pair {
            self.hex4(j + 8)
                .filter(|low| (0xDC00..0xE000).contains(low))
        } else {
            None
        };
        if let Some(low) = low {
            let cp = 0x10000 + ((code - 0xD800) << 10) + (low - 0xDC00);
            out.push(char::from_u32(cp).unwrap_or('\u{FFFD}'));
            return j + 12;
        }
        out.push(char::from_u32(code).unwrap_or('\u{FFFD}'));
        j + 6
    }

    /// 旧式八进制转义（`\0`、`\12`、`\177`）；`\0` 后面跟数字以外的字符是 NUL。
    fn octal_escape(&self, j: usize, out: &mut String) -> usize {
        let first = self.at(j + 1).and_then(|c| c.to_digit(8)).unwrap_or(0);
        if first == 0 && !self.at(j + 2).is_some_and(|c| c.is_ascii_digit()) {
            out.push('\0');
            return j + 2;
        }
        let max_len = if first <= 3 { 3 } else { 2 };
        let mut value = 0u32;
        let mut k = j + 1;
        while k < j + 1 + max_len {
            match self.at(k).and_then(|c| c.to_digit(8)) {
                Some(d) => {
                    value = value * 8 + d;
                    k += 1;
                }
                None => break,
            }
        }
        out.push(char::from_u32(value).unwrap_or('\u{FFFD}'));
        k
    }
}

// ── 调用表达式 ───────────────────────────────────────────────────────────────────

/// 被调方的形态。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Callee {
    /// `name(…)`
    Ident,
    /// `i18n.name(…)`：接收者是单个标识符且名字含 i18n（不分大小写）。
    I18nMember,
    /// 其它属性访问 `x.y.name(…)`、`this.name(…)`、`f().name(…)` 等。
    Member,
}

/// 第一个实参。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum FirstArg {
    /// 字符串字面量或无替换模板（值）。
    Literal(String),
    /// 模板表达式（头部文本）。
    Template(String),
    Other,
}

#[derive(Clone, Debug)]
pub(super) struct Call {
    pub(super) name: String,
    pub(super) callee: Callee,
    pub(super) first: FirstArg,
    /// 整个调用表达式（含被调方）的第一个记号。
    start: usize,
    /// 实参表的 `)`。
    end: usize,
}

fn is_punct(t: &Tok, p: &str) -> bool {
    t.kind == Kind::Punct && t.text == p
}

fn is_dot(t: &Tok) -> bool {
    is_punct(t, ".") || is_punct(t, "?.")
}

/// 位于 `(` 之前时不构成「被调方 / 被索引对象」的关键字。
fn is_operator_keyword(word: &str) -> bool {
    is_regex_prefix_keyword(word)
        || matches!(
            word,
            "if" | "while" | "for" | "switch" | "catch" | "with" | "function"
        )
}

/// 记号能否作为后缀表达式（调用 / 索引 / 属性访问）的左操作数的最后一个记号。
fn is_operand_end(t: &Tok) -> bool {
    match t.kind {
        Kind::Ident => !is_operator_keyword(&t.text),
        Kind::Punct => t.text == ")" || t.text == "]",
        Kind::Str | Kind::Template | Kind::Tail => true,
        Kind::Num | Kind::Regex | Kind::Head | Kind::Middle => false,
    }
}

/// 从闭合括号往回找配对的开括号；找不到返回 0。
fn match_open(toks: &[Tok], close_idx: usize, open: &str, close: &str) -> usize {
    let mut depth = 0i64;
    let mut k = close_idx;
    loop {
        let t = &toks[k];
        if is_punct(t, close) {
            depth += 1;
        } else if is_punct(t, open) {
            depth -= 1;
            if depth == 0 {
                return k;
            }
        }
        if k == 0 {
            return 0;
        }
        k -= 1;
    }
}

/// 从模板尾往回找它的模板头；找不到返回 0。
fn template_start(toks: &[Tok], tail_idx: usize) -> usize {
    let mut depth = 0i64;
    let mut k = tail_idx;
    loop {
        match toks[k].kind {
            Kind::Tail => depth += 1,
            Kind::Head => {
                depth -= 1;
                if depth == 0 {
                    return k;
                }
            }
            _ => {}
        }
        if k == 0 {
            return 0;
        }
        k -= 1;
    }
}

/// 从模板头往后找它的模板尾。
fn template_end(toks: &[Tok], head_idx: usize) -> Option<usize> {
    let mut depth = 0i64;
    for (k, t) in toks.iter().enumerate().skip(head_idx) {
        match t.kind {
            Kind::Head => depth += 1,
            Kind::Tail => {
                depth -= 1;
                if depth == 0 {
                    return Some(k);
                }
            }
            _ => {}
        }
    }
    None
}

/// 从 `(` 往后找配对的 `)`；找不到返回记号总数。
fn match_paren(toks: &[Tok], open_idx: usize) -> usize {
    let mut depth = 0i64;
    for (k, t) in toks.iter().enumerate().skip(open_idx) {
        if is_punct(t, "(") {
            depth += 1;
        } else if is_punct(t, ")") {
            depth -= 1;
            if depth == 0 {
                return k;
            }
        }
    }
    toks.len()
}

/// 以 `q` 结尾的后缀表达式的起点（`)` / `]` / 模板尾跳到配对处，再看前面是否还有被调方 / 被索引对象）。
fn group_start(toks: &[Tok], q: usize) -> usize {
    let mut q = q;
    loop {
        let t = &toks[q];
        let opener = if is_punct(t, ")") {
            match_open(toks, q, "(", ")")
        } else if is_punct(t, "]") {
            match_open(toks, q, "[", "]")
        } else if t.kind == Kind::Tail {
            template_start(toks, q)
        } else {
            return q;
        };
        match opener.checked_sub(1) {
            Some(prev) if prev < q && is_operand_end(&toks[prev]) => q = prev,
            _ => return opener,
        }
    }
}

/// 调用表达式的起点（被调方属性访问链的第一个记号），用于按 AST 前序排序。
fn expr_start(toks: &[Tok], name_idx: usize) -> usize {
    let mut p = name_idx;
    while p >= 2 && is_dot(&toks[p - 1]) {
        let mut q = p - 2;
        while q > 0 && is_punct(&toks[q], "!") {
            q -= 1;
        }
        let next = group_start(toks, q);
        if next >= p {
            break;
        }
        p = next;
    }
    p
}

/// `new a.b.name(…)` / `new name(…)`：被调链是纯标识符链且前面是 `new`——那是 NewExpression。
fn is_new_expression(toks: &[Tok], name_idx: usize) -> bool {
    let mut s = name_idx;
    while s >= 2 && is_punct(&toks[s - 1], ".") && toks[s - 2].kind == Kind::Ident {
        s -= 2;
    }
    if s >= 1 && is_dot(&toks[s - 1]) {
        return false;
    }
    s >= 1 && toks[s - 1].kind == Kind::Ident && toks[s - 1].text == "new"
}

/// `x.name` 的 `x` 是单个标识符（前面不是 `.` / `?.`）且名字含 i18n（不分大小写）。
fn is_i18n_receiver(toks: &[Tok], name_idx: usize) -> bool {
    if name_idx < 2 {
        return false;
    }
    let recv = &toks[name_idx - 2];
    let chained = name_idx >= 3 && is_dot(&toks[name_idx - 3]);
    recv.kind == Kind::Ident && !chained && recv.text.to_ascii_lowercase().contains("i18n")
}

fn ends_arg(toks: &[Tok], k: usize) -> bool {
    toks.get(k)
        .is_some_and(|t| is_punct(t, ",") || is_punct(t, ")"))
}

fn first_arg(toks: &[Tok], open: usize) -> FirstArg {
    let Some(t) = toks.get(open + 1) else {
        return FirstArg::Other;
    };
    match t.kind {
        Kind::Str | Kind::Template if ends_arg(toks, open + 2) => FirstArg::Literal(t.text.clone()),
        Kind::Head => match template_end(toks, open + 1) {
            Some(end) if ends_arg(toks, end + 1) => FirstArg::Template(t.text.clone()),
            _ => FirstArg::Other,
        },
        _ => FirstArg::Other,
    }
}

fn call_at(toks: &[Tok], i: usize) -> Option<Call> {
    let mut open = i + 1;
    if is_punct(toks.get(open)?, "?.") {
        open += 1;
    }
    if !is_punct(toks.get(open)?, "(") || is_new_expression(toks, i) {
        return None;
    }
    let member = i >= 1 && is_dot(&toks[i - 1]);
    let callee = if !member {
        Callee::Ident
    } else if is_i18n_receiver(toks, i) {
        Callee::I18nMember
    } else {
        Callee::Member
    };
    Some(Call {
        name: toks[i].text.clone(),
        callee,
        first: first_arg(toks, open),
        start: expr_start(toks, i),
        end: match_paren(toks, open),
    })
}

/// 名字在 `names` 里的全部调用表达式，按 AST 前序排列。
pub(super) fn find_calls(toks: &[Tok], names: &[&str]) -> Vec<Call> {
    let mut calls: Vec<Call> = toks
        .iter()
        .enumerate()
        .filter(|(_, t)| t.kind == Kind::Ident && names.contains(&t.text.as_str()))
        .filter_map(|(i, _)| call_at(toks, i))
        .collect();
    calls.sort_by(|a, b| a.start.cmp(&b.start).then(b.end.cmp(&a.end)));
    calls
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(src: &str) -> Vec<String> {
        tokenize(src)
            .into_iter()
            .filter(|t| matches!(t.kind, Kind::Str | Kind::Template))
            .map(|t| t.text)
            .collect()
    }

    const NAMES: [&str; 8] = [
        "t",
        "fmt",
        "tOr",
        "fmtOr",
        "fmtPlural",
        "plural",
        "tEnum",
        "tEnumOr",
    ];

    #[test]
    fn strings_skip_comments_and_regexes() {
        let src = "// t('c.x')\n/* 'c.y' */\nconst re = /'not.a.key'/g;\nconst a = x / 2 / 'k.z'.length;\nif (ok) /\"r\"/.test(s);\nconst s = \"a\\u0062c\" + 'd\\x2Ee' + `f.g`;";
        assert_eq!(strings(src), ["k.z", "abc", "d.e", "f.g"]);
    }

    #[test]
    fn templates_nest_and_keep_braces() {
        let src = "const s = `a${ {k: 'x.y'}.k + `in${'z.w'}` }b`; t('after.tpl');";
        assert_eq!(strings(src), ["x.y", "z.w", "after.tpl"]);
        let calls = find_calls(&tokenize(src), &NAMES);
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].first, FirstArg::Literal("after.tpl".into()));
    }

    #[test]
    fn call_shapes() {
        let src = "t('a.b'); i18n.fmt('c.d', 1); this.t('e.f'); a.b.t('g.h'); new t('n.n'); \
                   t(`p.${x}`); host.tEnum('class', v); t('x.y' + z); ctx.plural?.('q.r', n); I18N?.tOr('s.t')";
        let calls = find_calls(&tokenize(src), &NAMES);
        let shapes: Vec<(&str, Callee, FirstArg)> = calls
            .iter()
            .map(|c| (c.name.as_str(), c.callee, c.first.clone()))
            .collect();
        let lit = |s: &str| FirstArg::Literal(s.to_string());
        assert_eq!(
            shapes,
            [
                ("t", Callee::Ident, lit("a.b")),
                ("fmt", Callee::I18nMember, lit("c.d")),
                ("t", Callee::Member, lit("e.f")),
                ("t", Callee::Member, lit("g.h")),
                ("t", Callee::Ident, FirstArg::Template("p.".to_string())),
                ("tEnum", Callee::Member, lit("class")),
                ("t", Callee::Ident, FirstArg::Other),
                ("plural", Callee::Member, lit("q.r")),
                ("tOr", Callee::I18nMember, lit("s.t")),
            ]
        );
    }

    #[test]
    fn chained_calls_sort_outer_first() {
        let src = "x.t('a.a').fmt(`b.${c}`)";
        let calls = find_calls(&tokenize(src), &NAMES);
        let names: Vec<&str> = calls.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["fmt", "t"]);
    }
}
