# What the editor shows for roots

Run `python3 editor_probe.py` here with rust-analyzer and rust-src.
[These probes](editor_probe.py) open external Rust examples over LSP.

In the first draft the method list for a function obtained directly
from `Module` included `entry`. That spelling required the very context
we wanted to hide. The final root lab moves the optional explicit
driver comparison to `cx.entry(function)`. The callback-free spelling
`function.entry()` is available on a definition obtained from a
bound view. The scoped and lexical module views have the same methods.

With rust-analyzer 1.96.0 the unbound function suggested `visit`,
`with_entry` and `try_with_entry`. The method list no longer contained
`entry`. The bound view suggested `add_function`, `define` and
`resume`. The probes assert these role differences. The historical
feature in the previous lab is compiled separately.

| Hover in the caller | Display |
| --- | --- |
| Ordinary lexical block | `Block<'_, Place<'_, Lexical<'_>>, fn(i64, i64) -> i64>` |
| Helper borrowing either kind of module view | `fn repeat(m: &mut Bound<'_, impl Sized>, name: &str) -> Result<(), Error>` |
| Temporary operand | `Value<During<'_>, i64>` |
| Persistent result | `Id<i64>` |
| Persistent result with application brand | `Id<i64, Project>` |
| Session queue | `Vec<Session>` |

The full block hover still shows the root. Consumers do not spell that
type in the examples. A borrowed visit suggests `ret` because it receives
`&mut Block`. Moving through the borrow is still rejected with E0507.
Completion alone cannot establish callability. A more restrictive
receiver could improve that suggestion. Changes to the approved
instruction surface are outside this root investigation.

## Building without even the lexical dependency

```sh
python3 check.py 1.96.0 --no-macro
python3 check.py stable --no-macro
```

The driver disables the optional lexical examples and guard feature,
checks Cargo's compiled artifacts for absence of generativity, asserts
that the historical TLS feature is disabled and runs the remaining
examples and Rust controls. Use the same commands without the switch
to include the lexical and peer-comparison examples. This also checks
that no public macro invocation is required in the other callers.
