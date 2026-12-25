-- SPDX-License-Identifier: MIT OR Apache-2.0
-- Smoke fixture (`codemod-player-orders`; also run by fnv-codemod's tests). It sets nothing by
-- itself: PlayerOrders_Take gives the nine orders of the API 0.4 player interfaces and builds a
-- solid; none of them is ever given back here, so the engine has to when the mod is reloaded
-- or stopped by PlayerOrders_Fail.
local ids = {}

function on_init()
    for _, name in { "Take", "Fail" } do
        ids[script.register_function("PlayerOrders_" .. name, {}, "text")] = name
    end
    log.info("player-orders: ready, nothing taken")
end

local function must(what, ok, err)
    if not ok then
        error(what .. ": " .. err.message)
    end
end

function on_call(id)
    if ids[id] == "Fail" then
        -- A Lua error is only logged; running out of the call's budget stops the mod.
        log.info("player-orders: looping until the game stops it")
        while true do end
    end
    local cam, feel = nvf.third_person_camera, nvf.first_person_feel
    -- The first asks, so the engine works these out from here on.
    cam.posture()
    feel.state()
    nvf.player_gait.state()
    nvf.third_person_body.state()
    must("spot", cam.set_spot({ right = 60, up = 20, max_distance = 150 }))
    must("free camera", cam.set_free({ body = "hold" }))
    must("body offset", nvf.third_person_body.set_offset({ turn = 0.4 }))
    must("sprint", nvf.player_gait.set_sprint({ share = 1, speed = 1.8 }))
    must("ground weight", nvf.player_gait.set_ground_weight(0.5))
    must("weapon pace", feel.set_weapon_pace({ draw = 0.5, aim_up = 0.6, aim_down = 0.5, hands = 1.5 }))
    must("camera motion", feel.set_camera_motion(true))
    must("clip smoothing", feel.set_clip_smoothing(true))
    must("orbit", cam.start_orbit({ turn_across = 2, turn_up_down = 2, max_distance = 200 }))
    -- A solid far over the start, found with the box queries.
    local solid, err = nvf.greybox.add_solid(
        { x = -68450, y = 5000, z = 12000 },
        { x = -68300, y = 5150, z = 12150 },
        { r = 0.85, g = 0.2, b = 0.1 })
    must("solid", solid, err)
    local free, why = nvf.box_queries.overlap_box({ x = -68375, y = 5075, z = 13000 }, { x = 20, y = 20, z = 20 })
    must("overlap", free ~= nil, why)
    log.info("player-orders: nine orders taken, 1 solid built")
    return "taken"
end
