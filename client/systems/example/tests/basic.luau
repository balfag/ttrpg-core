-- Tests of the example system. Available here:
--   test(name, fn)                  registers a test
--   sheet(values)                   all field values for a character
--   run(action, values, dice)       runs an action; dice are the results the
--                                   rolls get, in order; returns
--                                   { say = {...}, rolls = {...}, changes = {...} }
--   initiative(values, dice)       rolls initiative; returns { value = n, rolls = {...} }
--   expect_eq(actual, expected, note)

test("defaults", function()
	local s = sheet({})
	expect_eq(s.hp_max, 14)
	expect_eq(s.defense, 12)
end)

test("shield adds defense", function()
	expect_eq(sheet({ agility = 3, shield = true }).defense, 15)
end)

test("check counts fives and sixes", function()
	local out = run("check_body", { name = "Ия", body = 3 }, { 6, 2, 5 })
	expect_eq(out.say, { "Ия: Тело — успехов 2 из 3" })
end)

test("attack rolls hit and damage", function()
	local out = run("attack", { name = "Ия", agility = 4, body = 1 }, { 10, 3 })
	expect_eq(out.say, { "Ия бьёт: попадание 14, урон 4" })
end)

test("rest restores health", function()
	local out = run("rest", { body = 1, hp = 3 }, {})
	expect_eq(out.changes, { hp = 12 })
end)

test("initiative adds agility", function()
	expect_eq(initiative({ agility = 3 }, { 12 }).value, 15)
end)
