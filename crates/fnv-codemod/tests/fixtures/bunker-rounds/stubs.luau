-- Stand-ins for the game, so that the bunker-rounds example can be played headless
-- (test `bunker_rounds_leaves_the_players_own_things_alone`). Loaded before the example's
-- scripts. World.items is each reference's inventory, World.at where it stands.

World = { items = { [0x14] = {} }, at = { [0x14] = 0 }, dead = {}, hp = 100, live = {}, next = 0xFF800000 }

local real = storage
Result = function(text) real.set("result", text) end

local function live(id) return World.live[id] or id end
local function bag(id)
    id = live(id)
    World.items[id] = World.items[id] or {}
    return World.items[id]
end
-- Anything not named below answers nothing and does nothing.
local function quiet(t)
    return setmetatable(t, { __index = function() return function() return true end end })
end

local kept = {}
storage = {
    get = function(k) return kept[k] end,
    set = function(k, v) kept[k] = v end,
    remove = function(k) kept[k] = nil end,
}
log = quiet({ warn = function(text) error("warned: " .. text) end })
forms = { by_editor_id = function() return nil end, resolve = function(_, id) return id end }
script = { register_function = function(name) return name end }
events, events_v02 = quiet({}), quiet({})
input = quiet({
    just_pressed = function() return false end,
    control_state = function() return { pressed = false } end,
})
actors = quiet({
    is_dead = function(r) return World.dead[live(r)] == true end,
    get_av = function() return World.hp end,
    equipped = function() return {} end,
    kill = function(r) World.dead[live(r)] = true end,
})
refs = {
    distance = function(a, b)
        a, b = World.at[live(a)], World.at[live(b)]
        assert(a and b, "unknown reference")
        return math.abs(a - b)
    end,
    position = function() return { x = 0, y = 0, z = 0 } end,
}
inventory = {
    count = function(r, item) return bag(r)[item] or 0 end,
    add = function(r, item, n) bag(r)[item] = (bag(r)[item] or 0) + n end,
    remove = function(r, item, n)
        local has = bag(r)[item] or 0
        assert(n > 0 and has >= n, "removed more than there is")
        bag(r)[item] = has > n and has - n or nil
    end,
    items = function(r)
        local out = {}
        for item, n in bag(r) do table.insert(out, { item = item, count = n }) end
        return out
    end,
}
content = {
    -- The mod gets an id of its own; events name the live reference.
    spawn_world_ref = function()
        World.next += 1
        local ref = World.next
        local id = ref - 0x800000
        World.live[ref] = id
        World.at[id] = ref
        return { ref_id = ref, handle = ref }
    end,
}
combat = { on_pre_damage = function(f) PreDamage = f end, melee_strike = function() return true end }
mod_scope, vfx, ai, audio, camera = quiet({}), quiet({}), quiet({}), quiet({}), quiet({})
hud_overlay, world_builder, player_barrier = quiet({}), quiet({}), quiet({})
player_weapons, viewmodel = quiet({}), quiet({})
coop_net = { get_lobby_status = function() return nil end }
