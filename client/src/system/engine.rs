//! Runs a package's Luau: formulas of computed fields, actions and tests.
//!
//! Scripts are sandboxed: the standard libraries are read-only, there is no
//! file, network or process access, memory is capped and every call has a
//! time limit. Formulas see only the character's fields and the pure
//! libraries; actions get a `ctx` with the sheet, dice and chat.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use mlua::{Function, Lua, Table, Value as LuaValue, VmState};
use serde::Serialize;

use super::dice::{self, DiceSource, Roll};
use super::package::{MANIFEST, Package, Problem, SCRIPT, Value, type_name};

const MEMORY_LIMIT: usize = 64 * 1024 * 1024;
const FORMULA_TIME: Duration = Duration::from_millis(250);
const ACTION_TIME: Duration = Duration::from_secs(2);
const TEST_TIME: Duration = Duration::from_secs(10);
/// Most chat lines one action may write.
const MAX_SAY: usize = 100;
/// Initiative is a whole number in this range, as the server keeps it.
pub const INITIATIVE_RANGE: std::ops::RangeInclusive<i32> = -99..=99;
/// The core's initiative roll for systems that do not define their own.
pub const CORE_INITIATIVE: &str = "1d20";

/// Field values of one character, by field id.
pub type Values = BTreeMap<String, Value>;

/// What an action did.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Outcome {
    /// Lines for the chat, in order.
    pub say: Vec<String>,
    pub rolls: Vec<Roll>,
    /// Editable fields the action changed, with their new values.
    pub changes: Values,
}

/// Result of one test from `tests/*.luau`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TestResult {
    pub file: String,
    pub name: String,
    /// `None` if the test passed.
    pub error: Option<String>,
}

/// Lua formula resolver. `state.values` holds the editable fields,
/// `state.formulas` the compiled formulas; reading a computed field from
/// `proxy` evaluates it once per sheet and catches cycles.
const PRELUDE: &str = r#"
local state = { values = {}, formulas = {}, cache = {}, visiting = {}, fields = {} }
local libs = {
    math = math, string = string, table = table, utf8 = utf8, bit32 = bit32,
    tostring = tostring, tonumber = tonumber, select = select, type = type,
    typeof = typeof, pairs = pairs, ipairs = ipairs, next = next,
    error = error, assert = assert, pcall = pcall, unpack = table.unpack,
    setmetatable = setmetatable, getmetatable = getmetatable, rawget = rawget,
    rawset = rawset, rawequal = rawequal, rawlen = rawlen,
}
local proxy = setmetatable({}, {
    __index = function(_, name)
        local formula = state.formulas[name]
        if formula ~= nil then
            local cached = state.cache[name]
            if cached ~= nil then return cached end
            if state.visiting[name] then
                error("formulas refer to each other in a circle through '" .. name .. "'", 0)
            end
            state.visiting[name] = true
            local value = formula()
            state.visiting[name] = nil
            if value == nil then
                error("the formula of '" .. name .. "' gave nil", 0)
            end
            state.cache[name] = value
            return value
        end
        if state.fields[name] then return state.values[name] end
        local lib = libs[name]
        if lib ~= nil then return lib end
        error("unknown name '" .. tostring(name) .. "'", 0)
    end,
    __newindex = function(_, name)
        error("formulas cannot assign '" .. tostring(name) .. "'", 0)
    end,
})
local function reset(values)
    state.values = values
    state.cache = {}
    state.visiting = {}
end
local function get(name)
    return proxy[name]
end
return state, proxy, reset, get, libs
"#;

/// A package loaded into a Luau state.
pub struct Engine {
    package: Package,
    lua: Lua,
    deadline: Rc<Cell<Option<Instant>>>,
    reset: Function,
    get: Function,
    libs: Table,
    /// The table `scripts/main.luau` returned; `None` without a script.
    actions: Option<Table>,
}

impl Engine {
    /// Compiles the package's formulas and script. Errors are the problems
    /// that stop it from running at all.
    pub fn new(package: Package) -> Result<Self, Vec<Problem>> {
        let in_manifest = |e: mlua::Error| {
            vec![Problem {
                file: MANIFEST.into(),
                message: clean(&e),
            }]
        };
        let lua = Lua::new();
        lua.set_memory_limit(MEMORY_LIMIT).map_err(in_manifest)?;
        lua.sandbox(true).map_err(in_manifest)?;
        let deadline: Rc<Cell<Option<Instant>>> = Rc::new(Cell::new(None));
        let watch = deadline.clone();
        lua.set_interrupt(move |_| match watch.get() {
            Some(limit) if Instant::now() > limit => {
                Err(mlua::Error::runtime("the script ran out of time"))
            }
            _ => Ok(VmState::Continue),
        });

        let (state, proxy, reset, get, libs): (Table, Table, Function, Function, Table) = lua
            .load(PRELUDE)
            .set_name("=prelude")
            .eval()
            .map_err(in_manifest)?;
        // Scripts reach `libs` through their environments; nobody may change it.
        libs.set_readonly(true);

        let mut problems = Vec::new();
        let fields = lua.create_table().map_err(in_manifest)?;
        let formulas = lua.create_table().map_err(in_manifest)?;
        for field in &package.manifest.fields {
            fields.set(field.id.as_str(), true).map_err(in_manifest)?;
            let Some(formula) = &field.formula else {
                continue;
            };
            let compiled = lua
                .load(format!("return ({formula})"))
                .set_name(format!("=formula of {}", field.id))
                .set_environment(proxy.clone())
                .into_function();
            match compiled {
                Ok(f) => formulas.set(field.id.as_str(), f).map_err(in_manifest)?,
                Err(e) => problems.push(Problem {
                    file: MANIFEST.into(),
                    message: format!("field {:?}: {}", field.id, clean(&e)),
                }),
            }
        }
        state.set("fields", fields).map_err(in_manifest)?;
        state.set("formulas", formulas).map_err(in_manifest)?;

        let mut engine = Self {
            package,
            lua,
            deadline,
            reset,
            get,
            libs,
            actions: None,
        };
        if !engine.package.script.trim().is_empty() {
            match engine.load_script() {
                Ok(actions) => engine.actions = Some(actions),
                Err(message) => problems.push(Problem {
                    file: SCRIPT.into(),
                    message,
                }),
            }
        }
        if problems.is_empty() {
            Ok(engine)
        } else {
            Err(problems)
        }
    }

    pub fn package(&self) -> &Package {
        &self.package
    }

    fn load_script(&self) -> Result<Table, String> {
        let env = self.sandbox_env().map_err(|e| clean(&e))?;
        let value: LuaValue = self.with_deadline(ACTION_TIME, || {
            self.lua
                .load(self.package.script.as_str())
                .set_name(format!("={SCRIPT}"))
                .set_environment(env)
                .eval()
        })?;
        match value {
            LuaValue::Table(t) => Ok(t),
            other => Err(format!(
                "the script must end with `return actions`, a table of functions; it returned {}",
                other.type_name()
            )),
        }
    }

    /// A fresh global table for scripts and tests that reads through to the
    /// pure libraries.
    fn sandbox_env(&self) -> mlua::Result<Table> {
        let env = self.lua.create_table()?;
        let meta = self.lua.create_table()?;
        meta.set("__index", self.libs.clone())?;
        meta.set_readonly(true);
        env.set_metatable(Some(meta))?;
        Ok(env)
    }

    fn with_deadline<T>(
        &self,
        limit: Duration,
        f: impl FnOnce() -> mlua::Result<T>,
    ) -> Result<T, String> {
        let outer = self.deadline.get();
        let mine = Instant::now() + limit;
        // A nested call never extends its caller's limit.
        self.deadline.set(Some(outer.map_or(mine, |o| o.min(mine))));
        let result = f();
        self.deadline.set(outer);
        result.map_err(|e| clean(&e))
    }

    /// Every field's value: inputs where given and valid, defaults for the
    /// rest, computed fields evaluated.
    pub fn evaluate(&self, inputs: &Values) -> Result<Values, Vec<Problem>> {
        let in_manifest = |message: String| Problem {
            file: MANIFEST.into(),
            message,
        };
        let mut out = Values::new();
        let mut problems = Vec::new();
        let editable = self
            .lua
            .create_table()
            .map_err(|e| vec![in_manifest(clean(&e))])?;
        for field in self
            .package
            .manifest
            .fields
            .iter()
            .filter(|f| !f.is_computed())
        {
            let value = match inputs.get(&field.id) {
                Some(v) if v.kind() == field.kind => clamp(field, v.clone()),
                Some(_) => {
                    problems.push(in_manifest(format!(
                        "field {:?} must be a {}",
                        field.id,
                        type_name(field.kind)
                    )));
                    field.default_value()
                }
                None => field.default_value(),
            };
            editable
                .set(
                    field.id.as_str(),
                    to_lua(&self.lua, &value).map_err(|e| vec![in_manifest(clean(&e))])?,
                )
                .map_err(|e| vec![in_manifest(clean(&e))])?;
            out.insert(field.id.clone(), value);
        }
        if let Err(e) = self.reset.call::<()>(editable) {
            return Err(vec![in_manifest(clean(&e))]);
        }
        for field in self
            .package
            .manifest
            .fields
            .iter()
            .filter(|f| f.is_computed())
        {
            let got = self.with_deadline(FORMULA_TIME, || {
                self.get.call::<LuaValue>(field.id.as_str())
            });
            match got.and_then(|v| from_lua(&v)) {
                Ok(v) if v.kind() == field.kind => {
                    out.insert(field.id.clone(), v);
                }
                Ok(v) => {
                    problems.push(in_manifest(format!(
                        "field {:?}: the formula gave a {}, the field is a {}",
                        field.id,
                        type_name(v.kind()),
                        type_name(field.kind)
                    )));
                    out.insert(field.id.clone(), field.kind.zero());
                }
                Err(message) => {
                    problems.push(in_manifest(format!("field {:?}: {message}", field.id)));
                    out.insert(field.id.clone(), field.kind.zero());
                }
            }
        }
        if problems.is_empty() {
            Ok(out)
        } else {
            Err(problems)
        }
    }

    /// Runs action `id` for a character with `inputs`, rolling with `dice`.
    pub fn run(
        &self,
        id: &str,
        inputs: &Values,
        dice: &mut dyn DiceSource,
    ) -> Result<Outcome, String> {
        self.run_inner(id, inputs, dice, ACTION_TIME)
    }

    fn run_inner(
        &self,
        id: &str,
        inputs: &Values,
        dice: &mut dyn DiceSource,
        limit: Duration,
    ) -> Result<Outcome, String> {
        if !self.package.manifest.actions.iter().any(|a| a.id == id) {
            return Err(format!("no action {id:?} in {MANIFEST}"));
        }
        let (mut outcome, ret) = self.call(id, inputs, dice, limit)?;
        match ret {
            LuaValue::Nil => {}
            LuaValue::String(s) => outcome.say.push(s.to_string_lossy()),
            other => {
                return Err(format!(
                    "action {id:?} returned {}; return nothing or text",
                    other.type_name()
                ));
            }
        }
        Ok(outcome)
    }

    /// Rolls a character's initiative: the system's `initiative` function,
    /// or the core's 1d20 if it has none. The number is rounded and kept in
    /// [`INITIATIVE_RANGE`]; the outcome holds the rolls behind it.
    pub fn initiative(
        &self,
        inputs: &Values,
        dice: &mut dyn DiceSource,
    ) -> Result<(i32, Outcome), String> {
        self.initiative_inner(inputs, dice, ACTION_TIME)
    }

    fn initiative_inner(
        &self,
        inputs: &Values,
        dice: &mut dyn DiceSource,
        limit: Duration,
    ) -> Result<(i32, Outcome), String> {
        let Some(id) = self.package.manifest.initiative.clone() else {
            return core_initiative(dice);
        };
        let (outcome, ret) = self.call(&id, inputs, dice, limit)?;
        let n = match ret {
            LuaValue::Integer(n) => n as f64,
            LuaValue::Number(n) if n.is_finite() => n,
            LuaValue::Number(_) => {
                return Err(format!(
                    "initiative {id:?} returned a number that is not finite"
                ));
            }
            other => {
                return Err(format!(
                    "initiative {id:?} returned {}; return a number",
                    other.type_name()
                ));
            }
        };
        Ok((initiative_value(n), outcome))
    }

    /// Calls function `id` of the script with a `ctx` for the character.
    fn call(
        &self,
        id: &str,
        inputs: &Values,
        dice: &mut dyn DiceSource,
        limit: Duration,
    ) -> Result<(Outcome, LuaValue), String> {
        let function: Function = self
            .actions
            .as_ref()
            .and_then(|t| t.get::<Option<Function>>(id).ok().flatten())
            .ok_or_else(|| format!("{SCRIPT} has no function {id:?} in the table it returns"))?;
        let sheet = self.evaluate(inputs).map_err(|p| join(&p))?;

        let outcome = RefCell::new(Outcome::default());
        let dice = RefCell::new(dice);
        let ret = self.with_deadline(limit, || {
            self.lua.scope(|scope| {
                let ctx = self.lua.create_table()?;
                let sheet_table = self.lua.create_table()?;
                for (k, v) in &sheet {
                    sheet_table.set(k.as_str(), to_lua(&self.lua, v)?)?;
                }
                sheet_table.set_readonly(true);
                ctx.set("sheet", sheet_table)?;
                ctx.set(
                    "roll",
                    scope.create_function(|lua, expr: String| {
                        let mut source = dice.borrow_mut();
                        let r = dice::roll(&expr, &mut **source).map_err(mlua::Error::runtime)?;
                        let t = roll_table(lua, &r)?;
                        outcome.borrow_mut().rolls.push(r);
                        Ok(t)
                    })?,
                )?;
                ctx.set(
                    "say",
                    scope.create_function(|_, text: LuaValue| {
                        let text = match text {
                            LuaValue::String(s) => s.to_string_lossy(),
                            LuaValue::Number(n) => Value::Number(n).display(),
                            LuaValue::Integer(n) => n.to_string(),
                            other => {
                                return Err(mlua::Error::runtime(format!(
                                    "ctx.say takes text, not {}",
                                    other.type_name()
                                )));
                            }
                        };
                        let mut o = outcome.borrow_mut();
                        if o.say.len() >= MAX_SAY {
                            return Err(mlua::Error::runtime("too many ctx.say lines"));
                        }
                        o.say.push(text);
                        Ok(())
                    })?,
                )?;
                ctx.set(
                    "set",
                    scope.create_function(|_, (name, value): (String, LuaValue)| {
                        let field = self.package.field(&name).ok_or_else(|| {
                            mlua::Error::runtime(format!("ctx.set: no field {name:?}"))
                        })?;
                        if field.is_computed() {
                            return Err(mlua::Error::runtime(format!(
                                "ctx.set: {name:?} is computed by a formula"
                            )));
                        }
                        let value = from_lua(&value).map_err(mlua::Error::runtime)?;
                        if value.kind() != field.kind {
                            return Err(mlua::Error::runtime(format!(
                                "ctx.set: {name:?} is a {}",
                                type_name(field.kind)
                            )));
                        }
                        outcome
                            .borrow_mut()
                            .changes
                            .insert(name, clamp(field, value));
                        Ok(())
                    })?,
                )?;
                ctx.set_readonly(true);
                function.call::<LuaValue>(ctx)
            })
        })?;
        Ok((outcome.into_inner(), ret))
    }

    /// Runs every test in `tests/*.luau`.
    pub fn run_tests(&self) -> Vec<TestResult> {
        let mut results = Vec::new();
        for (file, source) in &self.package.tests {
            match self.run_test_file(file, source) {
                Ok(mut r) => results.append(&mut r),
                Err(error) => results.push(TestResult {
                    file: file.clone(),
                    name: String::new(),
                    error: Some(error),
                }),
            }
        }
        results
    }

    fn run_test_file(&self, file: &str, source: &str) -> Result<Vec<TestResult>, String> {
        let registered: RefCell<Vec<(String, Function)>> = RefCell::new(Vec::new());
        let results = self.with_deadline(TEST_TIME, || {
            self.lua.scope(|scope| {
                let env = self.sandbox_env()?;
                env.set(
                    "test",
                    scope.create_function(|_, (name, f): (String, Function)| {
                        registered.borrow_mut().push((name, f));
                        Ok(())
                    })?,
                )?;
                env.set(
                    "sheet",
                    scope.create_function(|lua, values: Option<Table>| {
                        let inputs = values_from_table(values)?;
                        let sheet = self
                            .evaluate(&inputs)
                            .map_err(|p| mlua::Error::runtime(join(&p)))?;
                        let t = lua.create_table()?;
                        for (k, v) in &sheet {
                            t.set(k.as_str(), to_lua(lua, v)?)?;
                        }
                        Ok(t)
                    })?,
                )?;
                env.set(
                    "run",
                    scope.create_function(
                        |lua, (action, values, rolls): (String, Option<Table>, Option<Vec<u32>>)| {
                            let inputs = values_from_table(values)?;
                            let mut source = dice::ScriptedDice::new(rolls.unwrap_or_default());
                            let outcome = self
                                .run_inner(&action, &inputs, &mut source, TEST_TIME)
                                .map_err(mlua::Error::runtime)?;
                            outcome_table(lua, &outcome)
                        },
                    )?,
                )?;
                env.set(
                    "initiative",
                    scope.create_function(
                        |lua, (values, rolls): (Option<Table>, Option<Vec<u32>>)| {
                            let inputs = values_from_table(values)?;
                            let mut source = dice::ScriptedDice::new(rolls.unwrap_or_default());
                            let (value, outcome) = self
                                .initiative_inner(&inputs, &mut source, TEST_TIME)
                                .map_err(mlua::Error::runtime)?;
                            let t = outcome_table(lua, &outcome)?;
                            t.set("value", value)?;
                            Ok(t)
                        },
                    )?,
                )?;
                env.set(
                    "expect_eq",
                    scope.create_function(
                        |_, (actual, expected, note): (LuaValue, LuaValue, Option<String>)| {
                            if lua_equal(&actual, &expected) {
                                return Ok(());
                            }
                            let mut msg =
                                format!("expected {}, got {}", show(&expected), show(&actual));
                            if let Some(note) = note {
                                msg = format!("{note}: {msg}");
                            }
                            Err(mlua::Error::runtime(msg))
                        },
                    )?,
                )?;
                self.lua
                    .load(source)
                    .set_name(format!("={file}"))
                    .set_environment(env)
                    .exec()?;
                let mut out = Vec::new();
                for (name, f) in registered.borrow_mut().drain(..) {
                    let error = f.call::<()>(()).err().map(|e| clean(&e));
                    out.push(TestResult {
                        file: file.to_owned(),
                        name,
                        error,
                    });
                }
                Ok(out)
            })
        })?;
        if results.is_empty() {
            return Err("the file defines no test(name, function) calls".into());
        }
        Ok(results)
    }

    /// Problems found by running the package: formulas on the default sheet
    /// and actions declared without a function.
    pub fn runtime_problems(&self) -> Vec<Problem> {
        let mut out = match self.evaluate(&Values::new()) {
            Ok(_) => Vec::new(),
            Err(p) => p,
        };
        let defined = |id: &str| {
            self.actions
                .as_ref()
                .and_then(|t| t.get::<Option<Function>>(id).ok().flatten())
                .is_some()
        };
        for action in &self.package.manifest.actions {
            if !defined(&action.id) {
                out.push(Problem {
                    file: SCRIPT.into(),
                    message: format!(
                        "action {:?} is declared, but the returned table has no such function",
                        action.id
                    ),
                });
            }
        }
        if let Some(id) = &self.package.manifest.initiative
            && !defined(id)
        {
            out.push(Problem {
                file: SCRIPT.into(),
                message: format!(
                    "initiative {id:?} is declared, but the returned table has no such function"
                ),
            });
        }
        out
    }
}

/// Every problem in the package at `dir`: loading, structure, compiling and
/// running the formulas. Empty means it is ready to use.
pub fn check(package: Package) -> (Option<Engine>, Vec<Problem>) {
    let mut problems = package.structure_problems();
    match Engine::new(package) {
        Ok(engine) => {
            problems.extend(engine.runtime_problems());
            (Some(engine), problems)
        }
        Err(mut p) => {
            problems.append(&mut p);
            (None, problems)
        }
    }
}

/// The core's 1d20 initiative.
pub fn core_initiative(dice: &mut dyn DiceSource) -> Result<(i32, Outcome), String> {
    let roll = dice::roll(CORE_INITIATIVE, dice)?;
    let value = initiative_value(roll.total as f64);
    Ok((
        value,
        Outcome {
            rolls: vec![roll],
            ..Outcome::default()
        },
    ))
}

fn initiative_value(n: f64) -> i32 {
    (n.round() as i32).clamp(*INITIATIVE_RANGE.start(), *INITIATIVE_RANGE.end())
}

fn join(problems: &[Problem]) -> String {
    problems
        .iter()
        .map(|p| p.message.as_str())
        .collect::<Vec<_>>()
        .join("; ")
}

fn clamp(field: &super::package::Field, value: Value) -> Value {
    match value {
        Value::Number(mut n) => {
            if let Some(min) = field.min {
                n = n.max(min);
            }
            if let Some(max) = field.max {
                n = n.min(max);
            }
            Value::Number(n)
        }
        other => other,
    }
}

fn to_lua(lua: &Lua, v: &Value) -> mlua::Result<LuaValue> {
    Ok(match v {
        Value::Bool(b) => LuaValue::Boolean(*b),
        Value::Number(n) => LuaValue::Number(*n),
        Value::Text(t) => LuaValue::String(lua.create_string(t)?),
    })
}

fn from_lua(v: &LuaValue) -> Result<Value, String> {
    match v {
        LuaValue::Boolean(b) => Ok(Value::Bool(*b)),
        LuaValue::Number(n) if n.is_finite() => Ok(Value::Number(*n)),
        LuaValue::Number(_) => Err("the value is not a finite number".into()),
        LuaValue::Integer(n) => Ok(Value::Number(*n as f64)),
        LuaValue::String(s) => Ok(Value::Text(s.to_string_lossy())),
        other => Err(format!(
            "a field holds a number, text or boolean, not {}",
            other.type_name()
        )),
    }
}

fn values_from_table(t: Option<Table>) -> mlua::Result<Values> {
    let mut out = Values::new();
    if let Some(t) = t {
        for pair in t.pairs::<String, LuaValue>() {
            let (k, v) = pair?;
            out.insert(k, from_lua(&v).map_err(mlua::Error::runtime)?);
        }
    }
    Ok(out)
}

fn roll_table(lua: &Lua, r: &Roll) -> mlua::Result<Table> {
    let t = lua.create_table()?;
    t.set("expr", r.expr.as_str())?;
    t.set("total", r.total as f64)?;
    let dice = lua.create_table()?;
    for d in &r.dice {
        let die = lua.create_table()?;
        die.set("sides", d.sides)?;
        die.set("value", d.value)?;
        die.set("kept", d.kept)?;
        dice.push(die)?;
    }
    t.set("dice", dice)?;
    Ok(t)
}

fn outcome_table(lua: &Lua, o: &Outcome) -> mlua::Result<Table> {
    let t = lua.create_table()?;
    let say = lua.create_table()?;
    for line in &o.say {
        say.push(line.as_str())?;
    }
    t.set("say", say)?;
    let rolls = lua.create_table()?;
    for r in &o.rolls {
        rolls.push(roll_table(lua, r)?)?;
    }
    t.set("rolls", rolls)?;
    let changes = lua.create_table()?;
    for (k, v) in &o.changes {
        changes.set(k.as_str(), to_lua(lua, v)?)?;
    }
    t.set("changes", changes)?;
    Ok(t)
}

fn lua_equal(a: &LuaValue, b: &LuaValue) -> bool {
    match (a, b) {
        (LuaValue::Table(x), LuaValue::Table(y)) => {
            let keys = |t: &Table| t.pairs::<LuaValue, LuaValue>().count();
            keys(x) == keys(y)
                && x.pairs::<LuaValue, LuaValue>().all(|pair| {
                    pair.is_ok_and(|(k, v)| y.get::<LuaValue>(k).is_ok_and(|w| lua_equal(&v, &w)))
                })
        }
        (LuaValue::Integer(x), LuaValue::Number(y))
        | (LuaValue::Number(y), LuaValue::Integer(x)) => *x as f64 == *y,
        _ => a == b,
    }
}

fn show(v: &LuaValue) -> String {
    match v {
        LuaValue::String(s) => format!("{:?}", s.to_string_lossy()),
        LuaValue::Number(n) => Value::Number(*n).display(),
        LuaValue::Integer(n) => n.to_string(),
        LuaValue::Boolean(b) => b.to_string(),
        LuaValue::Nil => "nil".into(),
        LuaValue::Table(t) => {
            let items: Vec<String> = t
                .pairs::<LuaValue, LuaValue>()
                .flatten()
                .map(|(k, v)| format!("{}={}", show(&k), show(&v)))
                .collect();
            format!("{{{}}}", items.join(", "))
        }
        other => other.type_name().to_owned(),
    }
}

/// A one-line message without Rust-side tracebacks.
pub fn clean(e: &mlua::Error) -> String {
    match e {
        mlua::Error::CallbackError { cause, .. } => clean(cause),
        mlua::Error::WithContext { cause, .. } => clean(cause),
        mlua::Error::RuntimeError(m) | mlua::Error::SyntaxError { message: m, .. } => {
            m.lines().next().unwrap_or_default().to_owned()
        }
        mlua::Error::MemoryError(_) => "the script ran out of memory".into(),
        other => other
            .to_string()
            .lines()
            .next()
            .unwrap_or_default()
            .to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::dice::ScriptedDice;
    use crate::system::package::Manifest;
    use std::path::PathBuf;

    const MANIFEST_TEXT: &str = r#"
id = "demo"
name = "Demo"
version = "0.1.0"

[[field]]
id = "str"
label = "Strength"
type = "number"
default = 14
min = 1
max = 20

[[field]]
id = "hp"
label = "HP"
type = "number"
default = 10

[[field]]
id = "str_mod"
label = "Modifier"
type = "number"
formula = "math.floor((str - 10) / 2)"

[[field]]
id = "attack_bonus"
label = "Attack"
type = "number"
formula = "str_mod + 2"

[[action]]
id = "attack"
label = "Attack"

[[action]]
id = "rest"
label = "Rest"
"#;

    const SCRIPT_TEXT: &str = r#"
local actions = {}
function actions.attack(ctx)
    local r = ctx.roll("1d20+" .. ctx.sheet.attack_bonus)
    ctx.say("Attack: " .. r.total)
end
function actions.rest(ctx)
    ctx.set("hp", ctx.sheet.hp + 5)
    return "rested"
end
return actions
"#;

    fn engine(
        manifest: &str,
        script: &str,
        tests: &[(&str, &str)],
    ) -> Result<Engine, Vec<Problem>> {
        let manifest: Manifest = toml::from_str(manifest).unwrap();
        Engine::new(Package {
            dir: PathBuf::from("demo"),
            manifest,
            script: script.into(),
            tests: tests
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect(),
        })
    }

    #[test]
    fn evaluates_formulas_through_each_other() {
        let e = engine(MANIFEST_TEXT, SCRIPT_TEXT, &[]).unwrap();
        let sheet = e.evaluate(&Values::new()).unwrap();
        assert_eq!(sheet["str_mod"], Value::Number(2.0));
        assert_eq!(sheet["attack_bonus"], Value::Number(4.0));
        let inputs = Values::from([("str".to_owned(), Value::Number(99.0))]);
        let sheet = e.evaluate(&inputs).unwrap();
        assert_eq!(sheet["str"], Value::Number(20.0), "clamped to max");
        assert_eq!(sheet["str_mod"], Value::Number(5.0));
        assert!(e.runtime_problems().is_empty());
    }

    #[test]
    fn runs_actions_with_dice_chat_and_changes() {
        let e = engine(MANIFEST_TEXT, SCRIPT_TEXT, &[]).unwrap();
        let out = e
            .run("attack", &Values::new(), &mut ScriptedDice::new([15]))
            .unwrap();
        assert_eq!(out.say, ["Attack: 19"]);
        assert_eq!(out.rolls[0].total, 19);
        let out = e
            .run("rest", &Values::new(), &mut ScriptedDice::new([]))
            .unwrap();
        assert_eq!(out.changes["hp"], Value::Number(15.0));
        assert_eq!(out.say, ["rested"]);
        assert!(
            e.run("fly", &Values::new(), &mut ScriptedDice::new([]))
                .is_err()
        );
    }

    #[test]
    fn reports_formula_problems() {
        let cyclic = MANIFEST_TEXT.replace("str_mod + 2", "attack_bonus + 1");
        let e = engine(&cyclic, SCRIPT_TEXT, &[]).unwrap();
        let msg = join(&e.runtime_problems());
        assert!(msg.contains("circle"), "{msg}");

        let unknown = MANIFEST_TEXT.replace("str_mod + 2", "dex + 2");
        let msg = join(
            &engine(&unknown, SCRIPT_TEXT, &[])
                .unwrap()
                .runtime_problems(),
        );
        assert!(msg.contains("unknown name 'dex'"), "{msg}");

        let syntax = MANIFEST_TEXT.replace("str_mod + 2", "str_mod +");
        assert!(engine(&syntax, SCRIPT_TEXT, &[]).is_err());

        let wrong_type = MANIFEST_TEXT.replace("str_mod + 2", "'x'");
        let msg = join(
            &engine(&wrong_type, SCRIPT_TEXT, &[])
                .unwrap()
                .runtime_problems(),
        );
        assert!(msg.contains("gave a text"), "{msg}");
    }

    #[test]
    fn sandbox_blocks_escape_and_runaway_scripts() {
        let manifest = MANIFEST_TEXT.to_owned();
        for (script, needle) in [
            (
                "local a = {} function a.attack(ctx) while true do end end return a",
                "out of time",
            ),
            (
                "local a = {} function a.attack(ctx) math.floor = nil end return a",
                "readonly",
            ),
            (
                "local a = {} function a.attack(ctx) local t = {} for i = 1, 1e9 do t[i] = string.rep('x', 1e6) .. i end end return a",
                "memory",
            ),
            (
                "local a = {} function a.attack(ctx) return io.open('x') end return a",
                "nil",
            ),
        ] {
            let e = engine(&manifest, script, &[]).unwrap();
            let err = e
                .run("attack", &Values::new(), &mut ScriptedDice::new([]))
                .unwrap_err();
            assert!(err.contains(needle), "{script}: {err}");
        }
    }

    #[test]
    fn runs_package_tests() {
        let tests = r#"
test("modifier", function()
    expect_eq(sheet({ str = 18 }).str_mod, 4)
end)
test("attack uses the dice", function()
    local out = run("attack", { str = 10 }, { 7 })
    expect_eq(out.say, { "Attack: 9" })
end)
test("fails", function()
    expect_eq(1, 2, "one is not two")
end)
"#;
        let e = engine(MANIFEST_TEXT, SCRIPT_TEXT, &[("tests/basic.luau", tests)]).unwrap();
        let results = e.run_tests();
        assert_eq!(results.len(), 3);
        assert_eq!(results[0].error, None);
        assert_eq!(results[1].error, None);
        assert_eq!(
            results[2].error.as_deref(),
            Some("one is not two: expected 2, got 1")
        );
    }

    #[test]
    fn initiative_is_the_core_roll_unless_the_system_overrides_it() {
        let e = engine(MANIFEST_TEXT, SCRIPT_TEXT, &[]).unwrap();
        let (value, out) = e
            .initiative(&Values::new(), &mut ScriptedDice::new([13]))
            .unwrap();
        assert_eq!(value, 13);
        assert_eq!(out.rolls[0].expr, CORE_INITIATIVE);

        let manifest = format!("initiative = \"init\"\n{MANIFEST_TEXT}");
        let script = SCRIPT_TEXT.replace(
            "return actions",
            "function actions.init(ctx) return ctx.roll('1d20').total + ctx.sheet.str_mod + 0.4 end\nreturn actions",
        );
        let e = engine(&manifest, &script, &[]).unwrap();
        assert!(e.runtime_problems().is_empty());
        let inputs = Values::from([("str".to_owned(), Value::Number(18.0))]);
        let (value, out) = e.initiative(&inputs, &mut ScriptedDice::new([10])).unwrap();
        assert_eq!(value, 14, "rounded");
        assert_eq!(out.rolls.len(), 1);

        let huge = script.replace("+ 0.4", "+ 1000");
        let e = engine(&manifest, &huge, &[]).unwrap();
        let (value, _) = e
            .initiative(&Values::new(), &mut ScriptedDice::new([1]))
            .unwrap();
        assert_eq!(value, 99, "kept in range");

        let text = script.replace("ctx.roll('1d20').total + ctx.sheet.str_mod + 0.4", "'fast'");
        let e = engine(&manifest, &text, &[]).unwrap();
        let err = e
            .initiative(&Values::new(), &mut ScriptedDice::new([]))
            .unwrap_err();
        assert!(err.contains("return a number"), "{err}");

        let e = engine(&manifest, SCRIPT_TEXT, &[]).unwrap();
        let msg = join(&e.runtime_problems());
        assert!(msg.contains("initiative \"init\""), "{msg}");
        let tests =
            r#"test("init", function() expect_eq(initiative({ str = 10 }, { 5 }).value, 5) end)"#;
        let e = engine(&manifest, &script, &[("tests/i.luau", tests)]).unwrap();
        assert_eq!(e.run_tests()[0].error, None);
    }
}
