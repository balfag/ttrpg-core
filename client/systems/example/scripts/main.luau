-- Actions of the example system. Each function receives ctx:
--   ctx.sheet       read-only field values, computed ones included
--   ctx.roll(expr)  rolls dice, e.g. "1d20+3" or "4d6kh3"; returns
--                   { expr, total, dice = { { sides, value, kept }, ... } }
--   ctx.say(text)   writes a line to the chat
--   ctx.set(id, v)  changes an editable field
-- A returned string is written to the chat too.

local actions = {}

-- Rolls `pool` d6; every 5 or 6 is a success.
local function check(ctx, label, pool)
	local r = ctx.roll(pool .. "d6")
	local successes = 0
	for _, die in r.dice do
		if die.value >= 5 then
			successes += 1
		end
	end
	ctx.say(`{ctx.sheet.name}: {label} — успехов {successes} из {pool}`)
end

function actions.check_body(ctx)
	check(ctx, "Тело", ctx.sheet.body)
end

function actions.check_agility(ctx)
	check(ctx, "Ловкость", ctx.sheet.agility)
end

function actions.check_mind(ctx)
	check(ctx, "Разум", ctx.sheet.mind)
end

function actions.attack(ctx)
	local hit = ctx.roll("1d20+" .. ctx.sheet.agility)
	local damage = ctx.roll("1d6+" .. ctx.sheet.body)
	ctx.say(`{ctx.sheet.name} бьёт: попадание {hit.total}, урон {damage.total}`)
end

function actions.rest(ctx)
	ctx.set("hp", ctx.sheet.hp_max)
	return `{ctx.sheet.name} отдыхает: здоровье {ctx.sheet.hp_max}`
end

-- Initiative in a fight: not a button on the sheet, the tracker calls it.
-- It returns the number; the rolls are shown next to it.
function actions.initiative(ctx)
	return ctx.roll("1d20+" .. ctx.sheet.agility).total
end

return actions
