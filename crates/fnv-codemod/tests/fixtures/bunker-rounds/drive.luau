-- Plays the bunker-rounds example over the stand-ins of stubs.luau.

local P = 0x14
local init = on_init

local function weapon(key) return Layout.weapons[key].weap[2] end
local function ammo(key) return Layout.weapons[key].ammo[2] end
local function count(item) return inventory.count(P, item) end
local function ticks(secs)
    for _ = 1, math.ceil(secs / 0.5) do on_event("tick", { dt = 0.5 }) end
end
local function phase() return string.match(on_call("Rounds_Status", {}), "phase (%w+)") end
local function points() return tonumber((string.match(on_call("Rounds_Status", {}), "(%d+) points"))) end

local function begin()
    assert(on_call("Rounds_Start", {}) == 1)
    on_event_v02("movement-tick", { actor = P, feet = { x = 1.5 * Layout.TILE, y = Layout.TILE, z = 0 } })
    for _ = 1, 80 do
        ticks(0.5)
        if phase() == "playing" then return end
    end
    error("the run never began: " .. phase())
end

-- A zombie that is up: the id events name it by.
local function a_zombie()
    ticks(5)
    local up
    for ref, live in World.live do
        if ref == World.next then up = live end
    end
    return up
end

function on_init()
    init()
    -- The player brings a Varmint Rifle and 7 of its rounds, and has a companion.
    inventory.add(P, weapon("varmint"), 1)
    inventory.add(P, ammo("varmint"), 7)
    local friend = 0x1234
    World.at[friend] = 50000
    inventory.add(friend, 0x999, 3)

    begin()
    assert(count(weapon("pistol9")) == 1 and count(ammo("pistol9")) == Layout.weapons.pistol9.rounds)
    on_call("Rounds_Points", { 100000 })
    -- Their own rifle takes the second slot, then another weapon takes its place.
    on_call("Rounds_Use", { "varmint" })
    assert(count(weapon("varmint")) == 1, "none is added to one that is there")
    on_call("Rounds_Use", { "service" })
    ticks(5)
    assert(count(weapon("varmint")) == 1, "the player's own rifle is not taken away")
    assert(count(weapon("service")) == 1)
    on_call("Rounds_Use", { "trail" })
    ticks(5)
    assert(count(weapon("service")) == 0, "a replaced weapon of the run's goes")

    -- Only the run's own zombies count.
    local z = a_zombie()
    inventory.add(z, 0x777, 2)
    local before = points()
    on_event("death", { actor = friend, killer = P })
    on_event("hit", { target = friend, attacker = P })
    assert(inventory.count(friend, 0x999) == 3, "a companion keeps what they carry")
    assert(points() == before, "and pays nothing")
    on_event("hit", { target = z, attacker = P })
    on_event("death", { actor = z, killer = P })
    assert(inventory.count(z, 0x777) == 0 and points() > before)
    on_call("Rounds_Drop", { "insta" })
    ticks(0.5)
    assert(PreDamage({ target = friend, attacker = P, base_damage = 1 }) == nil, "One-Hit Kills spares them")

    -- The fatal blow is the game over; after it the player can be hurt.
    assert(PreDamage({ target = P, attacker = z, base_damage = 500 }).cancel)
    ticks(0.5)
    assert(phase() == "over")
    assert(PreDamage({ target = P, attacker = z, base_damage = 500 }) == nil)
    local function theirs(when)
        assert(count(weapon("varmint")) == 1 and count(ammo("varmint")) == 7, when .. ": their own rounds are there")
        for _, key in { "pistol9", "service", "trail" } do
            assert(count(weapon(key)) == 0, when .. ": the run's " .. key .. " is gone")
        end
        assert(count(ammo("pistol9")) == 0 and count(ammo("trail")) == 0, when)
        assert(storage.get("given") == nil, when)
    end
    theirs("game over")

    -- Rounds_Stop, with some of the player's own rounds fired too: none come back.
    begin()
    on_call("Rounds_Use", { "varmint" })
    inventory.remove(P, ammo("varmint"), count(ammo("varmint")) - 4)
    on_call("Rounds_Stop", {})
    assert(count(ammo("varmint")) == 4 and count(weapon("pistol9")) == 0)
    inventory.add(P, ammo("varmint"), 3)

    -- A game saved in a run and loaded: the note in the save tells what goes.
    begin()
    local note = storage.get("given")
    on_call("Rounds_Stop", {})
    inventory.add(P, weapon("pistol9"), 1)
    inventory.add(P, ammo("pistol9"), Layout.weapons.pistol9.rounds)
    storage.set("given", note)
    on_event("game-loaded", {})
    theirs("game loaded")
    Result("ok")
end
