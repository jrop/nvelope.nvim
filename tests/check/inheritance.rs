//! A class has to fit wherever its parent does.
use super::expects;

#[test]
fn a_field_of_a_child_has_to_fit_the_one_of_its_parent() {
    expects(
        r#"
--- @class demo.Base
--- @field kind string
--- @field size integer
--- @field label string
--- @field note? string
--- @class demo.Child: demo.Base
--- @field kind 'child'
--- @field size string -- expect: override-type-mismatch
--- @field label? string -- expect: override-type-mismatch
--- @field note string
--- @field extra boolean
local child = {}
return child
"#,
    );
}

#[test]
fn a_method_of_a_child_takes_what_the_one_of_its_parent_takes() {
    expects(
        r#"
--- @class demo.Base
local Base = {}
Base.__index = Base
--- @param x string
--- @return string|integer
function Base:go(x) return x end
function Base:stop() end
function Base:wait() end

--- @class demo.Child: demo.Base
local Child = setmetatable({}, { __index = Base })
Child.__index = Child
--- @param x string|boolean
--- @return string
function Child:go(x) return tostring(x) end
--- @param after integer
function Child:stop(after) print(after + 1) end -- expect: override-type-mismatch
--- @param after? integer
function Child:wait(after) print(after) end

--- @class demo.Other: demo.Base
local Other = setmetatable({}, { __index = Base })
Other.__index = Other
--- @param x 'a'
--- @return string
function Other:go(x) return x end -- expect: override-type-mismatch
--- @return boolean
function Other:stop() return true end
Other.wait = 5 -- expect: override-type-mismatch
return { Base = Base, Child = Child, Other = Other }
"#,
    );
}

#[test]
fn a_function_without_self_is_not_one_that_a_child_replaces() {
    expects(
        r#"
--- @class demo.Base
--- @field size integer
local Base = {}
Base.__index = Base
--- @param size integer
--- @return demo.Base
function Base.make(size) return setmetatable({ size = size }, Base) end

--- @class demo.Child: demo.Base
--- @field name string
local Child = setmetatable({}, { __index = Base })
Child.__index = Child
--- @param name string
--- @param size integer
--- @return demo.Child
function Child.make(name, size) return setmetatable({ name = name, size = size }, Child) end
return { Base = Base, Child = Child }
"#,
    );
}

#[test]
fn a_declared_method_may_name_the_class_it_is_in() {
    expects(
        r#"
--- @class demo.Base
--- @field go fun(self: demo.Base, n: integer): string
--- @class demo.Child: demo.Base
--- @field go fun(self: demo.Child, n: integer): string
--- @class demo.Other: demo.Base
--- @field go fun(self: demo.Other, n: integer): integer -- expect: override-type-mismatch
local child = {}
return child
"#,
    );
}

#[test]
fn a_child_gives_the_type_parameters_of_its_parent() {
    expects(
        r#"
--- @class demo.Base<T, R...>
--- @field first T
local Base = {}
Base.__index = Base
--- @return T
function Base:one() return self.first end
--- @param x T
function Base:take(x) print(x) end
--- @return R...
function Base:rest() error 'none' end

--- @class demo.Child<T, R...>: demo.Base<T, R...>
local Child = setmetatable({}, { __index = Base })
Child.__index = Child
--- @return T
function Child:one() return self.first end
--- @return R...
function Child:rest() error 'none' end

--- @class demo.Number: demo.Base<integer>
local Number = setmetatable({}, { __index = Base })
Number.__index = Number
--- @return integer
function Number:one() return 1 end
--- @param x string
function Number:take(x) print(x) end -- expect: override-type-mismatch
return { Base = Base, Child = Child, Number = Number }
"#,
    );
}

#[test]
fn a_child_may_return_itself_with_other_type_parameters() {
    expects(
        r#"
--- @class demo.Base<T, R...>
local Base = {}
Base.__index = Base
--- @return demo.Base<integer, T, R...>
function Base:count() error 'none' end

--- @class demo.Child<T, R...>: demo.Base<T, R...>
local Child = setmetatable({}, { __index = Base })
Child.__index = Child
--- @return demo.Child<integer, T, R...>
function Child:count() error 'none' end
return { Base = Base, Child = Child }
"#,
    );
}

/// Since Neovim 0.12, `vim.api.keyset.win_config` has a child class, for example.
#[test]
fn a_table_for_a_parent_can_only_have_the_fields_of_a_child_too() {
    expects(
        r#"
--- @class demo.Opts
--- @field title? string

--- @class demo.SavedOpts: demo.Opts
--- @field id? integer

--- @class demo.SharedOpts: demo.SavedOpts
--- @field owner? string

--- @param opts demo.Opts
local function open(opts)
  for key in pairs(opts) do assert(key ~= 'titel', 'unknown key ' .. key) end
end
open { title = 'Files', id = 1, owner = 'me' }
open { titel = 'Files' } -- expect: inject-field
"#,
    );
}

#[test]
fn knows_the_ways_to_give_a_class_the_methods_of_its_parent() {
    expects(
        r#"
--- @class demo.Panel
local Panel = {}
Panel.__index = Panel
function Panel:show() print(self) end
--- @param child table -- expect: bare-type
--- @param parent table -- expect: bare-type
local function extend(child, parent) return setmetatable(child, { __index = parent }) end

--- @class demo.A: demo.Panel
local A = extend({}, Panel)
A.__index = A
setmetatable({}, A):show()

--- @class demo.B: demo.Panel
local B = {}
B.__index = B
extend(B, Panel)
setmetatable({}, B):show()

--- @class demo.C: demo.Panel
local C = setmetatable({}, Panel)
C.__index = C
setmetatable({}, C):show()

--- @class demo.D: demo.Panel
local D = vim.tbl_extend('force', {}, Panel)
D.__index = D
setmetatable({}, D):show()

--- @class demo.E: demo.Panel
local E = { __index = Panel }
setmetatable({}, E):show()

--- @class demo.F: demo.C
local F = setmetatable({}, { __index = C })
F.__index = F
setmetatable({}, F):show()
"#,
    );
}

#[test]
fn an_object_finds_only_what_the_index_of_its_class_leads_to() {
    expects(
        r#"
--- @class demo.Panel
local Panel = {}
function Panel:show() print(self) end
local panel = setmetatable({}, Panel) -- expect: missing-fields
panel:show()
"#,
    );
    expects(
        r#"
--- @class demo.Panel
local Panel = {}
Panel.__index = Panel
function Panel:show() print(self) end
--- @class demo.Popup: demo.Panel
local Popup = {}
Popup.__index = Popup
local popup = setmetatable({}, Popup) -- expect: missing-fields
popup:show()
"#,
    );
}

#[test]
fn a_class_defines_the_operators_and_the_call_that_it_declares() {
    expects(
        r#"
--- @class demo.Vector
--- @operator unm: demo.Vector
local Vector = {}
Vector.__index = Vector
print(-setmetatable({}, Vector)) -- expect: missing-fields
"#,
    );
    expects(
        r#"
--- @class demo.Parser
--- @overload fun(text: string): string
local Parser = {}
print(Parser 'a') -- expect: call-non-callable
"#,
    );
}

#[test]
fn a_class_without_a_table_in_the_code_has_what_it_declares() {
    expects(
        r#"
--- @class demo.Handle
--- @field id integer
--- @overload fun(): string

--- @param handle demo.Handle
return function(handle)
  setmetatable(handle, { __gc = function() print 'closed' end })
  print(handle(), handle.id)
end
"#,
    );
}

#[test]
fn a_plain_table_can_stand_for_an_object_without_methods() {
    expects(
        r#"
--- @class demo.Point
--- @field x integer
local Point = {}
Point.__index = Point
--- @param point demo.Point|fun()
local function move(point)
  if getmetatable(point) ~= Point then point() end -- expect: call-non-callable
end
move { x = 1 }
"#,
    );
}

#[test]
fn a_plain_table_stands_for_an_object_only_with_its_methods() {
    expects(
        r#"
--- @class demo.Task
--- @field name string
local Task = {}
Task.__index = Task
Task.__tostring = function() return 'task' end
function Task:run() print(self.name) end
--- @param task demo.Task|fun()
local function go(task)
  if getmetatable(task) == Task then task:run() else task() end
end
go { name = 'a' } -- expect: missing-fields
local plain = { name = 'a' }
go(plain) -- expect: param-type-mismatch
--- @param task demo.Task
local function start(task) task:run() end
start { name = 'a' } -- expect: missing-fields
start(plain) -- expect: param-type-mismatch
start { name = 'a', run = function(self) print(self.name) end }
start(setmetatable({ name = 'a' }, Task))
"#,
    );
}
