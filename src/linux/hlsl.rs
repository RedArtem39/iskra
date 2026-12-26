//! HLSL в GLSL: ровно столько, сколько нужно шейдерам формата Windows Terminal. Число строк сохраняется, чтобы ошибки указывали на свою строку.
use std::collections::HashMap;

fn lex(s: &str) -> Vec<String> {
    let c: Vec<char> = s.chars().collect();
    let (mut v, mut i) = (vec![], 0);
    while i < c.len() {
        let a = i;
        let next = |i: usize| c.get(i).copied().unwrap_or('\0');
        if c[i] == '/' && next(i + 1) == '/' { while i < c.len() && c[i] != '\n' { i += 1; } continue; }
        if c[i] == '/' && next(i + 1) == '*' {
            i += 2;
            while i < c.len() && !(c[i] == '*' && next(i + 1) == '/') { if c[i] == '\n' { v.push("\n".into()); } i += 1; }
            i += 2;
            v.push(" ".into());
            continue;
        }
        if c[i] == '\n' { i += 1; }
        else if c[i].is_whitespace() { while i < c.len() && c[i].is_whitespace() && c[i] != '\n' { i += 1; } }
        else if c[i].is_alphabetic() || c[i] == '_' { while i < c.len() && (c[i].is_alphanumeric() || c[i] == '_') { i += 1; } }
        else if c[i].is_ascii_digit() || c[i] == '.' && next(i + 1).is_ascii_digit() {
            while i < c.len() && (c[i].is_ascii_alphanumeric() || c[i] == '.' || matches!(c[i], '+' | '-') && matches!(c[i - 1], 'e' | 'E') && !c[a..i].starts_with(&['0', 'x'])) { i += 1; }
        }
        else { i += if matches!((c[i], next(i + 1)), ('=' | '!' | '<' | '>' | '+' | '-' | '*' | '/' | '%' | '&' | '|' | '^', '=') | ('&', '&') | ('|', '|') | ('+', '+') | ('-', '-') | ('<', '<') | ('>', '>')) { 2 } else { 1 }; }
        v.push(c[a..i].iter().collect());
    }
    v
}
fn space(s: &str) -> bool { s.trim().is_empty() }
fn ident(s: &str) -> bool { s.starts_with(|c: char| c.is_alphabetic() || c == '_') }
fn next(v: &[String], mut i: usize) -> usize { i += 1; while i < v.len() && space(&v[i]) { i += 1; } i }
fn prev(v: &[String], i: usize) -> Option<usize> { (0..i).rev().find(|&i| !space(&v[i])) }
fn at(v: &[String], i: usize) -> &str { v.get(i).map_or("", |s| s) }
/// Парная скобка для открывающей в i.
fn pair(v: &[String], i: usize) -> usize {
    let mut d = 0;
    for j in i..v.len() { match v[j].as_str() { "(" | "[" | "{" => d += 1, ")" | "]" | "}" => { d -= 1; if d == 0 { return j; } } _ => {} } }
    v.len() - 1
}
/// Конец выражения: запятая, точка с запятой или закрывающая скобка своего уровня.
fn stop(v: &[String], mut i: usize) -> usize {
    while i < v.len() { match v[i].as_str() { "(" | "[" | "{" => i = pair(v, i), "," | ";" | ")" | "]" | "}" => return i, _ => {} } i += 1; }
    v.len()
}
fn clear(v: &mut [String]) { for t in v { if t != "\n" { t.clear(); } } }
fn is_type(s: &str) -> bool { matches!(s, "float" | "int" | "uint" | "bool") || s.len() >= 4 && ["vec", "mat", "ivec", "uvec", "bvec"].iter().any(|p| s.strip_prefix(p).is_some_and(|r| r.starts_with(|c: char| c.is_ascii_digit()))) }
fn wrap(v: &mut Vec<String>, a: usize, b: usize, ty: &str) { v.insert(b, ")".into()); v.insert(a, "(".into()); v.insert(a, ty.into()); }

fn word(s: &str) -> Option<String> {
    for (h, scalar, g) in [("float", "float", ""), ("half", "float", ""), ("double", "float", ""), ("min16float", "float", ""), ("int", "int", "i"), ("uint", "uint", "u"), ("bool", "bool", "b")] {
        let Some(r) = s.strip_prefix(h) else { continue };
        let b = r.as_bytes();
        match b.len() {
            0 => return Some(scalar.into()),
            1 if b[0] == b'1' => return Some(scalar.into()),
            1 if (b'2'..=b'4').contains(&b[0]) => return Some(format!("{g}vec{r}")),
            // Строки HLSL становятся столбцами GLSL, поэтому mul меняет множители местами
            3 if b[1] == b'x' => return Some(if b[0] == b[2] { format!("mat{}", b[0] as char) } else { format!("mat{r}") }),
            _ => {}
        }
    }
    Some(match s {
        "lerp" => "h_lerp", "frac" => "fract", "saturate" => "h_sat", "ddx" => "dFdx", "ddy" => "dFdy", "rsqrt" => "inversesqrt", "atan2" => "h_atan2", "fmod" => "h_fmod",
        "step" => "h_step", "pow" => "h_pow", "min" => "h_min", "max" => "h_max", "clamp" => "h_clamp", "smoothstep" => "h_smooth", "mul" => "h_mul", "dot" => "h_dot", "rcp" => "h_rcp", "mad" => "h_mad", "sincos" => "h_sincos", "log10" => "h_log10", "clip" => "h_clip",
        // В GLSL эти слова заняты
        "input" | "output" | "sample" | "texture" | "filter" | "common" | "active" | "partition" | "varying" | "attribute" | "mix" | "fract" | "mod" | "buffer" | "shared" | "patch" | "smooth" | "main" => return Some(format!("u_{s}")),
        _ => return None,
    }.into())
}
fn library() -> String {
    let mut s = String::from("#define h_mul(a,b) ((b)*(a))\n#define h_rcp(a) (1.0/(a))\n#define h_mad(a,b,c) ((a)*(b)+(c))\n#define h_sincos(a,b,c) {b=sin(a);c=cos(a);}\n#define h_log10(a) (log2(a)*0.30103)\n#define h_clip(a) if((a)<0.0)discard\nvec4 h_load(sampler2D t,ivec3 p){return texelFetch(t,p.xy,p.z);}\nvec4 h_load(sampler2D t,vec3 p){return texelFetch(t,ivec2(p.xy),int(p.z));}\n");
    s += "void h_dim(sampler2D t,out float w,out float h){vec2 s=vec2(textureSize(t,0));w=s.x;h=s.y;}\nvoid h_dim(sampler2D t,out uint w,out uint h){uvec2 s=uvec2(textureSize(t,0));w=s.x;h=s.y;}\nint h_min(int a,int b){return min(a,b);}\nint h_max(int a,int b){return max(a,b);}\nint h_clamp(int a,int b,int c){return clamp(a,b,c);}\n";
    s += "float h_dot(float a,float b){return a*b;}\n";
    for d in 2..=4 { s += &format!("float h_dot(vec{d} a,vec{d} b){{return dot(a,b);}}\nfloat h_dot(vec{d} a,float b){{return dot(a,vec{d}(b));}}\nfloat h_dot(float a,vec{d} b){{return dot(vec{d}(a),b);}}\n"); }
    // HLSL сам растягивает число до вектора в любом аргументе
    for (n, args, body) in [("h_sat", 1, "clamp(a,0.0,1.0)"), ("h_step", 2, "step(a,b)"), ("h_pow", 2, "pow(a,b)"), ("h_min", 2, "min(a,b)"), ("h_max", 2, "max(a,b)"), ("h_atan2", 2, "atan(a,b)"), ("h_fmod", 2, "(a-b*trunc(a/b))"), ("h_lerp", 3, "mix(a,b,c)"), ("h_clamp", 3, "clamp(a,b,c)"), ("h_smooth", 3, "smoothstep(a,b,c)")] {
        s += &format!("float {n}({}){{return {body};}}\n", ["float a", "float b", "float c"][..args].join(","));
        for d in 2..=4 {
            for m in 1..1 << args {
                let (mut p, mut pre) = (vec![], String::new());
                for i in 0..args { let c = ['a', 'b', 'c'][i]; if m >> i & 1 == 1 { p.push(format!("vec{d} {c}")); } else { p.push(format!("float {c}_")); pre += &format!("vec{d} {c}=vec{d}({c}_);"); } }
                s += &format!("vec{d} {n}({}){{{pre}return {body};}}\n", p.join(","));
            }
        }
    }
    s
}

/// Возвращает всё до текста пользователя, сам текст и хвост с main.
pub fn glsl(src: &str) -> Result<(String, String, String), String> {
    let mut v = lex(src);
    if v.iter().any(|t| t == "RWTexture2D" || t == "StructuredBuffer") { return Err("такие буферы здесь не поддержаны".into()); }
    let mut structs: HashMap<String, Vec<(String, String)>> = HashMap::new();
    let mut params: Option<Vec<(String, String, String)>> = None;
    // Объявления верхнего уровня и семантики
    let mut i = 0;
    while i < v.len() {
        let n = next(&v, i);
        match v[i].as_str() {
            "Texture2D" => {
                let mut a = n;
                if at(&v, a) == "<" { while a < v.len() && v[a] != ">" { a += 1; } a = next(&v, a); }
                let (name, e) = (word(at(&v, a)).unwrap_or_else(|| at(&v, a).into()), stop(&v, a));
                clear(&mut v[i..e]);
                v[i] = format!("uniform sampler2D {name}");
                i = e;
            }
            "SamplerState" | "SamplerComparisonState" => {
                let e = (i..v.len()).scan(0, |d, j| { match v[j].as_str() { "{" => *d += 1, "}" => *d -= 1, _ => {} } Some((j, *d)) }).find(|&(j, d)| d == 0 && v[j] == ";").map_or(v.len() - 1, |x| x.0);
                clear(&mut v[i..=e]);
                i = e;
            }
            "cbuffer" => {
                let mut b = n;
                while b < v.len() && v[b] != "{" { b += 1; }
                let e = pair(&v, b);
                clear(&mut v[i..b]);
                v[i] = format!("layout(std140) uniform h_block{i} ");
                strip(&mut v, b + 1, e);
                let f = next(&v, e);
                if at(&v, f) != ";" { v[e] = "};".into(); }
                i = e;
            }
            "struct" => {
                let name = at(&v, n).to_string();
                let b = next(&v, n);
                let e = pair(&v, b);
                structs.insert(name, strip(&mut v, b + 1, e).into_iter().map(|p| (p.1, p.2)).collect());
                i = e;
            }
            "[" => {
                let word = at(&v, n).to_string();
                if ["unroll", "loop", "branch", "flatten", "fastopt", "allow_uav_condition"].contains(&word.as_str()) { let e = pair(&v, i); clear(&mut v[i..=e]); i = e; }
            }
            "{" => {
                // Внутри функций семантик нет, но атрибуты циклов есть
                let e = pair(&v, i);
                let mut j = i;
                while j < e { if v[j] == "[" && ["unroll", "loop", "branch", "flatten", "fastopt"].contains(&at(&v, next(&v, j))) { let q = pair(&v, j); clear(&mut v[j..=q]); j = q; } j += 1; }
                i = e;
            }
            "(" if prev(&v, i).is_some_and(|p| ident(&v[p])) && !v[..i].iter().rev().take_while(|t| *t != "\n").any(|t| t == "#") => {
                let (f, e) = (prev(&v, i).unwrap(), pair(&v, i));
                let list = strip(&mut v, i + 1, e);
                if v[f] == "main" { params = Some(list); }
                let c = next(&v, e);
                if at(&v, c) == ":" { let mut q = c; while q < v.len() && v[q] != "{" && v[q] != ";" { v[q].clear(); q += 1; } }
                i = e;
            }
            _ => {}
        }
        i += 1;
    }
    // Слова
    for i in 0..v.len() {
        if !ident(&v[i]) { if v[i].ends_with('h') && v[i].starts_with(|c: char| c.is_ascii_digit()) && !v[i].starts_with("0x") { v[i].pop(); } continue; }
        if v[i] == "static" { v[i].clear(); continue; }
        if prev(&v, i).is_some_and(|p| v[p] == ".") { continue; }
        if let Some(w) = word(&v[i]) { v[i] = w; }
    }
    v.retain(|t| !t.is_empty());
    // Методы текстур
    let mut i = 0;
    while i < v.len() {
        let (d, m) = (next(&v, i), next(&v, next(&v, i)));
        let o = next(&v, m);
        if ident(&v[i]) && at(&v, d) == "." && at(&v, o) == "(" {
            let (f, sampler) = match at(&v, m) { "Sample" | "SampleBias" => ("texture", true), "SampleLevel" => ("textureLod", true), "SampleGrad" => ("textureGrad", true), "Load" => ("h_load", false), "GetDimensions" => ("h_dim", false), _ => ("", false) };
            if !f.is_empty() {
                let name = v[i].clone();
                if sampler { let e = stop(&v, o + 1); if at(&v, e) != "," { return Err(format!("{name}.{}: не хватает координат", v[m])); } clear(&mut v[o..=e]); }
                clear(&mut v[d..=m]);
                (v[i], v[d], v[m], v[o]) = (f.into(), "(".into(), name, ",".into());
            }
        }
        i += 1;
    }
    v.retain(|t| !t.is_empty());
    // Приведения (float3)x
    let mut i = 0;
    while i < v.len() {
        if v[i] == "(" && is_type(at(&v, next(&v, i))) && at(&v, next(&v, next(&v, i))) == ")" && prev(&v, i).is_none_or(|p| !ident(&v[p]) || v[p] == "return") {
            let (t, c) = (next(&v, i), next(&v, next(&v, i)));
            let ty = v[t].clone();
            let mut e = next(&v, c);
            while matches!(at(&v, e), "-" | "+" | "!") { e = next(&v, e); }
            if at(&v, e) == "(" { e = pair(&v, e); } else if v.get(e).is_some_and(|t| ident(t)) && at(&v, next(&v, e)) == "(" { e = pair(&v, next(&v, e)); }
            loop { let n = next(&v, e); match at(&v, n) { "." => e = next(&v, n), "[" => e = pair(&v, n), _ => break } }
            v.insert(e + 1, ")".into());
            clear(&mut v[i..=c]);
            (v[i], v[t]) = (ty, "(".into());
        }
        i += 1;
    }
    v.retain(|t| !t.is_empty());
    casts(&mut v);
    let list = params.ok_or("нет функции main")?;
    let (mut vars, mut args) = (String::new(), vec![]);
    let value = |sem: &str| { let s = sem.to_uppercase(); if s.starts_with("SV_POS") || s == "POSITION" { "vec4(gl_FragCoord.xy, 0.0, 1.0)" } else if s.starts_with("TEXCOORD") { "(gl_FragCoord.xy / h_size)" } else { "" } };
    for (k, (ty, name, sem)) in list.iter().enumerate() {
        if let Some(f) = structs.get(ty) {
            vars += &format!("{ty} p{k}; ");
            for (n, s) in f { let e = value(s); if !e.is_empty() { vars += &format!("p{k}.{n} = {}{e}{}; ", if e.starts_with('(') { "vec2(" } else { "vec4(" }, ")"); } }
        } else {
            let t = word(ty).unwrap_or(ty.clone());
            let e = value(sem);
            if e.is_empty() { return Err(format!("main: неизвестный параметр {name}")); }
            let e = if t == "vec4" && e.starts_with('(') { format!("{e}, 0.0, 1.0") } else { e.into() };
            vars += &format!("{t} p{k} = {t}({e}); ");
        }
        args.push(format!("p{k}"));
    }
    Ok((library(), v.concat(), format!("\nvoid main() {{ {vars}h_out = u_main({}); }}\n", args.join(", "))))
}
/// Убирает ": СЕМАНТИКА" между a и b, возвращает поля: тип, имя, семантика.
fn strip(v: &mut [String], a: usize, b: usize) -> Vec<(String, String, String)> {
    let mut out = vec![];
    let (mut words, mut sem, mut i): (Vec<String>, String, usize) = (vec![], String::new(), a);
    while i <= b {
        let t = v[i].clone();
        if t == ":" {
            let n = next(v, i);
            sem = at(v, n).into();
            let mut e = n;
            if at(v, next(v, n)) == "(" { e = pair(v, next(v, n)); }
            clear(&mut v[i..=e]);
            i = e;
        } else if t == "," || t == ";" || i == b {
            words.retain(|w| !matches!(w.as_str(), "in" | "const" | "nointerpolation" | "linear"));
            if words.len() >= 2 { out.push((words[0].clone(), words[1].clone(), std::mem::take(&mut sem))); }
            words.clear();
        } else if ident(&t) { words.push(t); }
        i += 1;
    }
    out
}
/// HLSL растягивает и обрезает векторы молча, GLSL нет: оборачиваем объявления, присваивания и return в нужный тип.
fn casts(v: &mut Vec<String>) {
    let mut types: HashMap<String, String> = HashMap::new();
    let (mut i, mut depth, mut ret) = (0, 0, String::new());
    while i < v.len() {
        match v[i].as_str() { "{" => depth += 1, "}" => depth -= 1, _ => {} }
        let start = prev(v, i).is_none_or(|p| matches!(v[p].as_str(), ";" | "{" | "}" | ")" | "(" | "const" | "," | "else"));
        if v[i] == "#" { while i < v.len() && v[i] != "\n" { i += 1; } continue; }
        if v[i] == "return" && depth > 0 && is_type(&ret) {
            let (a, e) = (next(v, i), stop(v, i + 1));
            if at(v, a) != ";" { wrap(v, a, e, &ret); }
        } else if is_type(&v[i]) && start && ident(at(v, next(v, i))) {
            let ty = v[i].clone();
            let mut n = next(v, i);
            if depth == 0 && at(v, next(v, n)) == "(" { ret = ty; i = n; continue; }
            loop {
                types.insert(v[n].clone(), ty.clone());
                let mut q = next(v, n);
                if at(v, q) == "[" { types.remove(&v[n]); q = next(v, pair(v, q)); }
                let mut e = q;
                if at(v, q) == "=" { let a = next(v, q); e = stop(v, a); if at(v, a) == "{" { let b = pair(v, a); v[b] = ")".into(); v[a] = "(".into(); v.insert(a, format!("{ty}[]")); e += 1; } else { wrap(v, a, e, &ty); e += 3; } }
                n = next(v, e);
                if at(v, e) != "," || !ident(at(v, n)) || is_type(at(v, n)) || matches!(at(v, n), "in" | "out" | "inout" | "const") { break; }
            }
        } else if start && ident(&v[i]) && types.contains_key(&v[i]) {
            let mut ty = types[&v[i]].clone();
            let mut q = next(v, i);
            if at(v, q) == "." && ty.contains("vec") { let f = next(v, q); let k = at(v, f).len(); ty = if k == 1 { ty.starts_with("vec").then_some("float").unwrap_or("") .into() } else { ty.replace(|c: char| c.is_ascii_digit(), &k.to_string()) }; q = next(v, f); }
            if at(v, q) == "=" && is_type(&ty) { let a = next(v, q); let e = stop(v, a); wrap(v, a, e, &ty); }
        }
        i += 1;
    }
}
