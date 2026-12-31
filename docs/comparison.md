# nvelope compared with lua_ls and EmmyLua

nvelope is strict on purpose. If a value may be nil, or a change may have
invalidated a proof, `nvl check` reports it. It does not guess in favor of your
code.

That strictness has a target. nvelope mainly serves Neovim plugins. It also
serves LuaJIT programs in general. It does not try to cover Lua 5.3, Lua 5.4,
or Lua 5.5.

This page says where nvl is stricter than
[lua_ls](https://github.com/LuaLS/lua-language-server) and
[EmmyLua](https://github.com/EmmyLuaLs/emmylua-analyzer-rust), where those
tools are ahead, and where nvl still falls short.

## The short version

- **At the time of this writing, nvl was the strictest of the three inside its
  target scope.** In our probes, it rejected real defects that both other tools
  accepted.
- **EmmyLua is the closest general Lua competitor.** It catches nil list
  indexing, unresolved requires, and correlated return tuples.
- **lua_ls has the widest ecosystem and the most mature editor experience.**
- **LuaLS and EmmyLua cover more Lua.** They support Lua 5.1 through 5.5. nvl
  supports Lua 5.1 and LuaJIT.

## What nvl enforces

A type is a promise. A test gives a proof for one line, and a later write or
call can take that proof away. nvl follows that rule for values, fields,
tables, and callbacks.

The probes below used default settings and warning severity where the tool
supports it. "Reported" means the tool flagged the defect. "None" means it did
not.

| Program or defect | nvl | lua_ls 3.19.4 | emmylua_check 0.25.1 |
| --- | --- | --- | --- |
| Read a list item that may be nil | `need-check-nil` | none | reported |
| Read a missing key from `table<string, string>` | `need-check-nil` | none | none |
| A callee clears a field after a nil test | `need-check-nil` | none | none |
| An opaque callback runs after a nil test | `need-check-nil` | none | none |
| A constructor returns before setting a required field | `missing-fields` | none | none |
| Pass `string[]` where `(string\|integer)[]` can receive writes | `param-type-mismatch` | none | no variance check |
| Test one callback result and use the other | `need-check-nil` | none | none |
| Index `vim.json.decode` output without a test | `need-check-unknown` | none | none |
| Compare `'n'\|'v'` with `'nn'` | `never-equal` | none | none |
| Two modules require each other | `require-cycle` | none | none |
| Require a module that does not exist | `unresolved-require` | none | reported |
| Use `@return_overload` to relate two results | accepts the correct code | false `need-check-nil` | accepts the correct code |

All three tools caught a simple nilable return used with `:upper()`. The other
tools are not weak on basic nil checks.

nvl also reports project rules that the other tools leave to separate tools or
settings. Examples are missing parameter types, explicit `any`, implicit `any`,
unused functions, impossible `or` branches, `require` cycles, names shared by
vendored copies, and Markdown examples that promise a finding.

The goal is enforcement, not suggestions. nvl calls most type failures errors.
It fails CI on errors by default, and `--fail-on-warnings` makes warnings fail
too.

## Where lua_ls and EmmyLua are ahead

- **Lua versions.** They support Lua 5.1 through 5.5. nvl targets Lua 5.1 and
  LuaJIT, and it lowers newer LuaJIT syntax to Lua 5.1. Use another checker for
  Lua 5.3, Lua 5.4, or Lua 5.5 code.
- **Library and annotation surface.** They read more library definitions and
  more annotation forms. Examples include EmmyLua flags enums and LuaLS version
  tags and doc links. nvl reads the LuaCATS that its checker enforces and adds
  `Readonly`, `unknown`, `return_overload`, async functions, and its project
  tags. It also has its own forms, such as `Readonly`, strict `unknown`, and
  project tags like `@writes` and `@intrinsic`. A project that uses nvl-only
  `Readonly` needs a declaration for other editors, as [the reference](reference.md#check)
  says.
- **Configuration.** They let projects tune ignored paths, single rules, and
  output formats such as JSON and SARIF. nvl starts strict for everyone. A project
  can give each code [another level](reference.md#levels), or turn off one finding
  with `@diagnostic`, but a rule has no options of its own.
- **Editor features.** nvl provides hover, completion, rename, signature help,
  definition, references, symbols, highlights, code actions, and formatting from the same checker. LuaLS
  and EmmyLua provide more LSP features and have larger editor integrations.
- **Maturity and ecosystem.** LuaLS is the mature ecosystem default. EmmyLua is
  an active Rust analyzer with broad Lua support. nvl has a smaller ecosystem
  and a narrower scope.

## Where nvl falls short today

- **Known holes.** [tests/check/misses.rs](../tests/check/misses.rs) records
  wrong programs that nvl accepts. Examples include metamethod side effects, a
  coroutine that ended or never started, an `xpcall` handler, a NaN table key,
  and a cast from `Readonly` to a mutable list. We did not compare these cases
  against the other tools. They are nvl gaps either way.
- **Noise without annotations.** nvl expects typed code. On `blink.cmp`, a real
  plugin without nvl annotations, it reported 1064 errors and 158 warnings. Many
  come from strict rules such as `missing-param-type`. A project can turn such codes
  off at first, but adoption on an existing codebase still takes work.
- **Markdown blocks.** `nvl check` reads fenced `lua` blocks in Markdown. A
  placeholder example needs `lua nocheck`, or the check reports a syntax error.
- **Not a proof of correctness.** A passing check does not prove that the
  program is right. `any` and `unknown` need care, and runtime behavior still
  needs tests. `nvl check` reports each `any`, but it still trusts it.

## Speed

Strict does not mean slow. A check of 130 real Lua files took about a second.

| Project | Lua files | nvl check | emmylua_check | lua-language-server |
| --- | --- | --- | --- | --- |
| `blink.cmp` | 130 | about 0.8 s | about 1.0 s | about 10.6 s |
| `oil.nvim` | 58 | about 0.86 s | about 1.0 s | about 3.05 s |

These are spot timings, not a benchmark. Each tool applied a different rule set.
nvl also checked Markdown blocks. The table shows that nvl is fast enough for
CI, not that it wins a speed contest.

## Choosing

- **Use nvl for a Neovim plugin or a LuaJIT program** when you want strict
  enforcement, LuaCATS types, and one checker for the CLI, LSP, CI, and Markdown
  examples.
- **Use LuaLS for general Lua**, Lua 5.3 to 5.5, the largest library and editor
  ecosystem, and extensive configuration.
- **Use EmmyLua for a strict general Lua CI check** outside nvelope's scope, with
  Rust speed, broad Lua versions, and flexible output formats.
- **Do not use nvl for Lua 5.3, Lua 5.4, or Lua 5.5.** Its scope is Neovim first
  and LuaJIT second. That is the scope, and the limit.

## How this comparison was made

This comparison is from 2026-12-29. It uses nvl 0.8.8, lua-language-server
3.19.4, and emmylua_check 0.25.1. EmmyLua Check shares its engine with
emmylua_ls. LuaLS has a 4.0 preview that changes its type system, so this page
does not cover that preview.

The evidence is 16 small probe programs and two plugin trees. Each probe used
default diagnostics at warning severity where the tool supports it. Both
external tools loaded the Neovim 0.13 runtime definitions. nvl read the same
Neovim runtime through its `neovim` library.

The probes are small, and default settings differ from tuned team settings. A
team that enables stricter options in LuaLS or EmmyLua can catch more. These
results show the default shape of each tool.
