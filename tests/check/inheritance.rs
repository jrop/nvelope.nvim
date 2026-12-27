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
