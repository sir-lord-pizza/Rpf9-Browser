type Method = (&'static str, u8, u8, bool);

const BUILTINS: &[(usize, &str, &[Method])] = include!("../../rpfscript/src/builtins.in");

// The list has no name for these, but their methods say it: only Interlocked has CompareExchange, and only Lock has
// TryEnter without being given an object.
fn known_type(index: usize, name: &str) -> &str {
    match index {
        71 => "Interlocked",
        73 => "Lock",
        _ => name,
    }
}

// The scripts wait for it with a list of tasks, and then read the result of each task.
fn known_method<'a>(index: usize, at: usize, name: &'a str) -> &'a str {
    match (index, at) {
        (46, 8) => "WhenAll",
        _ => name,
    }
}

/// The short name of a type.
pub fn type_name(index: u32) -> Option<&'static str> {
    let (at, name, _) = BUILTINS.iter().find(|(at, ..)| *at == index as usize)?;
    Some(known_type(*at, name)).filter(|name| !only_a_number(name, "builtin"))
}

fn full_name(index: usize, name: &str) -> String {
    let generic = match index {
        74 | 97 | 98 => "_2",
        91..=96 => "_1",
        _ => "",
    };
    let space = match name {
        _ if !generic.is_empty() => "System.Collections.Generic",
        "MemberInfo" | "MethodBase" | "MethodInfo" | "FieldInfo" | "EventInfo" | "PropertyInfo" | "ParameterInfo" | "MemberTypes" | "BindingFlags" => "System.Reflection",
        "Task" | "TaskStatus" => "System.Threading.Tasks",
        "CancellationToken" | "CancellationTokenSource" | "Interlocked" | "Lock" => "System.Threading",
        "IAsyncStateMachine" => "System.Runtime.CompilerServices",
        "BitArray" | "Comparer" | "DictionaryEntry" | "ArrayList" => "System.Collections",
        _ if (83..=90).contains(&index) => "System.Collections",
        _ => "System",
    };
    format!("{space}.{name}{generic}")
}

fn only_a_number(name: &str, before: &str) -> bool {
    name.strip_prefix(before).is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// The built in .NET types and their methods, as the two lists that OpenRage reads.
pub fn lists() -> [(&'static str, String); 2] {
    let mut types = String::from("index\tname\n");
    let mut methods = String::from("type_index\tmethod_index\twrapper_path\n");
    for (index, name, own) in BUILTINS {
        let name = known_type(*index, name);
        if only_a_number(name, "builtin") {
            continue;
        }
        let full = full_name(*index, name);
        types += &format!("{index}\t{full}\n");
        for (at, (method, ..)) in own.iter().enumerate() {
            let method = known_method(*index, at, method);
            if !only_a_number(method, "m") {
                let method = if method == ".ctor" { "Ctor" } else { method };
                methods += &format!("{index}\t{at}\t{full}.{method}\n");
            }
        }
    }
    [("builtin-types.tsv", types), ("builtin-methods.tsv", methods)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn types_have_their_namespace_and_type_arguments() {
        let [(_, types), _] = lists();
        for row in ["0\tSystem.Object", "74\tSystem.Collections.Generic.Dictionary_2", "91\tSystem.Collections.Generic.IEnumerable_1"] {
            assert!(types.lines().any(|l| l == row), "{row}");
        }
        assert_eq!(types.lines().count(), 71);
    }

    #[test]
    fn a_name_that_is_only_a_number_is_left_out() {
        let [(_, types), (_, methods)] = lists();
        assert!(!types.contains("builtin"));
        assert!(methods.lines().skip(1).all(|l| !only_a_number(l.rsplit('.').next().unwrap(), "m")));
        assert!(methods.lines().any(|l| l == "0\t0\tSystem.Object.Ctor"));
        assert_eq!(methods.lines().count(), 565);
    }
}
