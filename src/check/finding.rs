use crate::parser::{Edit, Span};
use std::collections::BTreeMap;
use std::fmt;

/// What a finding does to a check.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    /// The program may do the wrong thing, or the checker cannot tell.
    Error,
    /// The code works but needs a cleanup.
    Warning,
    /// Nothing shows the finding. What the code does to the types stays the same.
    Off,
}

impl Level {
    pub const ALL: [Level; 3] = [Level::Error, Level::Warning, Level::Off];

    /// The level as `nvelope.json` writes it.
    pub fn name(self) -> &'static str {
        match self {
            Level::Error => "error",
            Level::Warning => "warning",
            Level::Off => "off",
        }
    }
}

macro_rules! codes {
    ($($code:ident $name:literal $level:ident $about:literal)*) => {
        /// What kind of mistake a finding is about.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum Code { $($code),* }

        impl Code {
            pub const ALL: &[Code] = &[$(Code::$code),*];

            pub fn name(self) -> &'static str {
                match self { $(Code::$code => $name),* }
            }

            /// The level in a project that does not choose one.
            pub fn default_level(self) -> Level {
                match self { $(Code::$code => Level::$level),* }
            }

            /// What the code reports, in one sentence.
            pub fn about(self) -> &'static str {
                match self { $(Code::$code => $about),* }
            }
        }
    };
}

// The findings at one place are shown in this order.
codes! {
    AccessInvisible "access-invisible" Warning "A use of a private or a protected field in a file that may not use it."
    AssignTypeMismatch "assign-type-mismatch" Error "A value that does not fit the type of the variable or the field that gets it."
    BareType "bare-type" Warning "A `table` or a `function` in an annotation, which does not say what it holds or takes."
    CallNonCallable "call-non-callable" Error "A call of a value that is not a function."
    CastTypeMismatch "cast-type-mismatch" Error "A cast to a type that the value cannot have."
    DefinitionBody "definition-body" Warning "A function with code in a file that opens with `---@meta`, which nothing checks."
    Deprecated "deprecated" Warning "A use of a field whose definition has `--- @deprecated`."
    DiscardReturns "discard-returns" Warning "A call that drops the results of a `--- @nodiscard` function."
    DuplicateDocParam "duplicate-doc-param" Error "A second `@param` for one name."
    DuplicateIndex "duplicate-index" Error "A key that a table constructor writes twice."
    DuplicateType "duplicate-type" Warning "A class with a field, an alias, or a global of a definition file, that has another type in another file."
    ElseAfterReturn "else-after-return" Warning "An `else` after branches that all return."
    ExplicitAny "explicit-any" Warning "An `any` in an annotation."
    GaveUp "gave-up" Error "A file whose check takes too much work, which is a bug in nvl."
    IfWrapsFunctionBody "if-wraps-function-body" Warning "An `if` that wraps a whole function body."
    ImplicitAny "implicit-any" Warning "A variable that is `any` although no annotation says so."
    InjectField "inject-field" Error "An assignment to a field that the type of the table does not have."
    InvalidFormat "invalid-format" Error "A format string with a conversion that does not exist."
    InvalidType "invalid-type" Error "A type in an annotation that cannot be read."
    LostVariable "lost-variable" Error "A variable from outside in a function that goes to `string.dump`."
    MissingAsync "missing-async" Warning "A function that may suspend its coroutine and has no `--- @async`."
    MissingFields "missing-fields" Error "A table that lacks fields which its type needs."
    MissingParamType "missing-param-type" Error "A parameter without a type."
    MissingParameter "missing-parameter" Error "A call with too few arguments."
    MissingReturn "missing-return" Error "A function that can end without the value that it has to return."
    NeedCheckNil "need-check-nil" Error "A use of a value that may be nil."
    NeedCheckUnknown "need-check-unknown" Error "A use of an `unknown` value that no code tested."
    NestingDepth "nesting-depth" Warning "Blocks that are nested more than 4 deep."
    NeverEqual "never-equal" Error "A comparison of two values that can never be equal."
    NeverTrue "never-true" Warning "An `or` whose left side is always false or nil."
    NoGoto "no-goto" Warning "A `goto` or a label."
    NotYieldable "not-yieldable" Error "A function that suspends in a place that cannot wait for it."
    OperandTypeMismatch "operand-type-mismatch" Error "An operator on a value that does not support it."
    OverrideTypeMismatch "override-type-mismatch" Error "A field or a method of a child class that does not fit the one of its parent."
    ParamTypeMismatch "param-type-mismatch" Error "An argument that does not fit the type of its parameter."
    Readonly "readonly" Error "A write to a value whose type is `Readonly`."
    RedefinedLocal "redefined-local" Warning "A local that hides another local of the same function."
    RedundantCast "redundant-cast" Warning "A cast to the type that the value already has."
    RedundantParameter "redundant-parameter" Error "A call with too many arguments."
    RequireCycle "require-cycle" Error "Modules that load each other."
    ReturnTypeMismatch "return-type-mismatch" Error "A `return` whose value does not fit the declared type."
    SharedName "shared-name" Error "A name that every vendored copy of a library would share."
    Syntax "syntax" Error "Code that cannot be read."
    UnbalancedAssignments "unbalanced-assignments" Error "An assignment with more variables than values."
    UncheckedCast "unchecked-cast" Off "A cast that says more about a value than the code proves."
    UndefinedDocParam "undefined-doc-param" Error "A `@param` or a `@writes` whose name the function does not have."
    UndefinedField "undefined-field" Error "A read of a field that the value does not have."
    UndefinedGlobal "undefined-global" Error "A global that neither LuaJIT, nor a library or a definition file of the project, nor the file itself defines."
    UndefinedType "undefined-type" Error "A type name that nothing declares."
    UnknownIntrinsic "unknown-intrinsic" Error "An `@intrinsic` that nvl does not know."
    UnmetExpect "unmet-expect" Error "An `-- expect:` comment in Markdown whose line has no such finding."
    UnreachableCode "unreachable-code" Warning "Code after a statement that never ends or always leaves."
    UnresolvedRequire "unresolved-require" Error "A `require` of a module that does not exist."
    UnusedDisable "unused-disable" Warning "A `@diagnostic` comment that turns off nothing."
    UnusedFunction "unused-function" Warning "A function that nothing uses."
    UnusedLocal "unused-local" Warning "A local that is never read."
    UseBeforeAssign "use-before-assign" Error "A read of a variable or a field that may not have a value yet."
    ZeroStep "zero-step" Error "A `for` loop whose step is 0."
}

impl Code {
    /// Whether the finding says that the rest of its file was not checked. A check that hides
    /// this would pass without a reason.
    pub fn is_fixed(self) -> bool {
        matches!(self, Code::Syntax | Code::GaveUp)
    }

    /// Whether the fix is only a suggestion. An editor offers it, and `nvl check --fix` leaves it.
    pub fn needs_judgment(self) -> bool {
        self == Code::MissingParamType
    }
}

/// The levels that a project chooses.
#[derive(Clone, Debug, Default)]
pub struct Levels(pub BTreeMap<Code, Level>);

impl Levels {
    pub fn of(&self, code: Code) -> Level {
        self.0.get(&code).copied().unwrap_or_else(|| code.default_level())
    }

    pub fn count_off(&self) -> usize {
        self.0.values().filter(|level| **level == Level::Off).count()
    }
}

impl fmt::Display for Code {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str(self.name())
    }
}

#[derive(Clone, Debug)]
pub struct Finding {
    pub path: String,
    pub span: Span,
    pub code: Code,
    pub message: String,
    /// Edits that cannot change what the code does.
    pub fix: Option<Vec<Edit>>,
}
