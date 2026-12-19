use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;

/// Native CSP Online Lua script giving every player on the server an authentic
/// No Hesi style Overtake / Near Miss / Speed Combo HUD!
pub const NO_HESI_OVERTAKE_LUA: &str = r#"-- No Hesi Style Overtake Score & Combo HUD (AC Server Launcher)
-- Works automatically on any CSP 0.1.76+ client with zero external dependencies.

local requiredSpeedKmh = 95
local totalScore = 0
local comboMeter = 1.0
local comboTimer = 0.0
local maxComboTime = 6.0
local personalBest = 0
local passedCars = {}
local messages = {}
local lastCollisionTime = 0
local simTime = 0

local function addMessage(text, color)
    table.insert(messages, 1, { text = text, color = color, life = 2.4 })
    if #messages > 4 then
        table.remove(messages)
    end
end

function script.update(dt)
    local sim = ac.getSim()
    local player = ac.getCar(0)
    if not sim or not player then return end

    simTime = simTime + dt
    local speed = player.speedKmh or 0

    -- Reset combo on hard crash (like No Hesi!)
    if (player.collisionDepth or 0) > 0.025 and (simTime - lastCollisionTime) > 1.2 then
        lastCollisionTime = simTime
        if totalScore > 0 then
            if totalScore > personalBest then
                personalBest = math.floor(totalScore)
            end
            addMessage('CRASH! SCORE SAVED: ' .. math.floor(totalScore), rgbm(1, 0.28, 0.35, 1))
            totalScore = 0
            comboMeter = 1.0
            comboTimer = 0
        end
    end

    -- Combo decay timer
    if comboTimer > 0 then
        comboTimer = comboTimer - dt
        if comboTimer <= 0 then
            if totalScore > personalBest then
                personalBest = math.floor(totalScore)
            end
            comboTimer = 0
            comboMeter = 1.0
        end
    end

    -- High speed sustain bonus
    if speed > 175 and not player.isInPitlane then
        local speedPts = (speed - 160) * 0.14 * comboMeter * dt
        totalScore = totalScore + speedPts
        if totalScore > personalBest then
            personalBest = math.floor(totalScore)
        end
    end

    -- Detect close overtakes / near misses against AI traffic and other cars
    if speed >= requiredSpeedKmh and not player.isInPitlane then
        local pPos = player.position
        local pFwd = player.look
        local count = sim.carsCount or 1

        for i = 1, count - 1 do
            local other = ac.getCar(i)
            if other and other.isConnected and not other.isInPitlane then
                local diff = other.position - pPos
                local dist = diff:length()

                if dist < 6.5 and dist > 0.5 then
                    local state = passedCars[i] or { cooldown = 0, wasAhead = false, minDist = 99 }
                    local ahead = diff:dot(pFwd) > 0

                    if ahead then
                        state.wasAhead = true
                        if dist < state.minDist then
                            state.minDist = dist
                        end
                    elseif state.wasAhead and (simTime - state.cooldown) > 2.5 then
                        -- Player just passed this car!
                        state.wasAhead = false
                        state.cooldown = simTime
                        local minD = math.min(state.minDist, dist)
                        state.minDist = 99

                        local basePts = 180
                        local label = 'OVERTAKE'
                        local col = rgbm(0.30, 0.90, 0.55, 1)

                        if minD < 2.4 and speed > 155 then
                            basePts = 500
                            label = 'NO HESI!!'
                            col = rgbm(1.0, 0.25, 0.45, 1)
                        elseif minD < 3.4 then
                            basePts = 320
                            label = 'NEAR MISS!'
                            col = rgbm(1.0, 0.80, 0.18, 1)
                        end

                        local gained = math.floor(basePts * comboMeter)
                        totalScore = totalScore + gained
                        if totalScore > personalBest then
                            personalBest = math.floor(totalScore)
                        end
                        comboMeter = math.min(10.0, comboMeter + 0.35)
                        comboTimer = maxComboTime

                        addMessage(string.format('%s  +%d  (x%.1f)', label, gained, comboMeter), col)
                    end

                    passedCars[i] = state
                elseif passedCars[i] and dist > 20 then
                    passedCars[i].wasAhead = false
                    passedCars[i].minDist = 99
                end
            end
        end
    end

    -- Fade event messages
    for i = #messages, 1, -1 do
        messages[i].life = messages[i].life - dt
        if messages[i].life <= 0 then
            table.remove(messages, i)
        end
    end
end

function script.drawUI()
    local sim = ac.getSim()
    if not sim or sim.isReplayActive then return end

    local winSize = vec2(290, 128)
    local pos = vec2((sim.windowWidth - winSize.x) * 0.5, 22)

    ui.beginTransparentWindow('nohesi_overtake_hud', pos, winSize)

    -- Dark glass background panel
    ui.drawRectFilled(vec2(0, 0), vec2(290, 88), rgbm(0.05, 0.06, 0.09, 0.78), 10)
    ui.drawRect(vec2(0, 0), vec2(290, 88), rgbm(0.95, 0.18, 0.38, 0.85), 10, 0, 1.5)

    -- Header
    ui.setCursor(vec2(14, 8))
    ui.dwriteText('NO HESI  •  OVERTAKE', 12, rgbm(0.95, 0.28, 0.45, 1))
    ui.setCursor(vec2(178, 8))
    ui.dwriteText(string.format('PB: %d', personalBest), 12, rgbm(0.75, 0.80, 0.88, 1))

    -- Score & Combo
    ui.setCursor(vec2(14, 28))
    ui.dwriteText(string.format('%d', math.floor(totalScore)), 30, rgbm(1, 1, 1, 1))

    local comboCol = comboMeter >= 4.0 and rgbm(1, 0.25, 0.45, 1)
        or (comboMeter >= 2.0 and rgbm(1, 0.82, 0.2, 1) or rgbm(0.3, 0.9, 0.55, 1))
    ui.setCursor(vec2(198, 34))
    ui.dwriteText(string.format('x%.1f', comboMeter), 24, comboCol)

    -- Combo timer bar
    local frac = math.max(0, math.min(1, comboTimer / maxComboTime))
    ui.drawRectFilled(vec2(14, 72), vec2(276, 78), rgbm(0.18, 0.20, 0.26, 0.9), 3)
    if frac > 0.01 then
        ui.drawRectFilled(vec2(14, 72), vec2(14 + 262 * frac, 78), comboCol, 3)
    end

    -- Floating event feed below card
    local y = 94
    for i = 1, math.min(#messages, 2) do
        local m = messages[i]
        local alpha = math.min(1, m.life * 1.2)
        ui.setCursor(vec2(16, y))
        ui.dwriteText(m.text, 13, rgbm(m.color.r, m.color.g, m.color.b, alpha))
        y = y + 17
    end

    ui.endTransparentWindow()
end
"#;

/// Lightweight embedded HTTP micro-server that serves `nohesi_overtake.lua`
/// to every connecting CSP client via `http://{ServerIP}:<port>/nohesi_overtake.lua`.
/// Synthesize a realistic, soft seamless 4.4s police siren loop (22050 Hz, 16-bit mono PCM WAV)
/// with smooth Whelen-style Wail + Yelp sweeps, gentle low-pass filtering (no harsh buzz),
/// and a subtle air-reflection echo tail.
pub fn generate_police_siren_wav() -> Vec<u8> {
    let sample_rate: u32 = 22_050;
    let duration_sec: f32 = 4.4;
    let num_samples = (sample_rate as f32 * duration_sec) as usize;
    let data_bytes = (num_samples * 2) as u32;

    let mut out = Vec::with_capacity(44 + data_bytes as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&(sample_rate * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_bytes.to_le_bytes());

    let mut phase: f32 = 0.0;
    let mut lp_state: f32 = 0.0;
    let two_pi = std::f32::consts::TAU;
    let inv_sr = 1.0 / sample_rate as f32;
    let delay_len = 2400usize; // ~109 ms subtle highway echo reflection
    let mut dry_buf = vec![0.0f32; num_samples];

    for i in 0..num_samples {
        let t = i as f32 * inv_sr;
        // Smooth organic Wail (0..2.8s) + softer Yelp (2.8..4.4s)
        let freq = if t < 2.8 {
            let p = t / 2.8;
            let curve = (0.5 - 0.5 * (p * two_pi).cos()).powf(0.9);
            580.0 + curve * 520.0
        } else {
            let p = (t - 2.8) / 1.6;
            let curve = 0.5 - 0.5 * (p * 3.0 * two_pi).cos();
            630.0 + curve * 540.0
        };

        phase += two_pi * freq * inv_sr;
        if phase > two_pi {
            phase -= two_pi;
        }

        // Warm electronic horn tone (predominantly fundamental, soft 2nd harmonic, no harsh distortion)
        let raw = phase.sin() * 0.86 + (phase * 2.0).sin() * 0.14;
        // 1-pole low-pass filter softens high-frequency harshness like real exterior air absorption
        lp_state += 0.16 * (raw - lp_state);
        dry_buf[i] = lp_state;
    }

    for i in 0..num_samples {
        let echo_idx = (i + num_samples - delay_len) % num_samples;
        let sample = dry_buf[i] * 0.82 + dry_buf[echo_idx] * 0.18;

        let fade_samples = 220usize;
        let env = if i < fade_samples {
            i as f32 / fade_samples as f32
        } else if i >= num_samples - fade_samples {
            (num_samples - 1 - i) as f32 / fade_samples as f32
        } else {
            1.0
        };

        let pcm = (sample * env * 0.36 * i16::MAX as f32)
            .clamp(i16::MIN as f32, i16::MAX as f32) as i16;
        out.extend_from_slice(&pcm.to_le_bytes());
    }

    out
}

/// Native CSP Online Lua script rendering:
/// - Subtle screen-edge red/blue strobe reflections (NO top text banner!)
/// - 3D red/blue rooftop & grille emergency LED bar on active pursuing Police & Phantom units
/// - Soft proximity-scaled looping siren audio fetched from `/siren.wav` via `ui.MediaPlayer()`
/// - Live Pursuit Survival Timer & Server Top Escapes Leaderboard polled from `/pursuit_state.json`
pub const POLICE_LIGHTS_LUA: &str = r#"-- AC Server Launcher: Subtle Edge Strobes, Soft Siren & Live Pursuit Timer / Leaderboard
local SIREN_URL = '__SIREN_URL__'
local STATE_URL = '__STATE_URL__'
local simTime = 0
local activeUnitDist = 9999
local activeRelSpeed = 0
local activeChasers = 0
local sirenPlayer = nil
local sirenStarted = false

local pollTimer = 0
local serverActiveSec = 0
local serverChasers = 0
local isServerPursuit = false
local leaderboard = {}
local lastSeenTouchTs = 0
local caughtFlashTimer = 0
local caughtLastSec = 0
local caughtBy = ''

local function fmtTime(sec)
    local t = math.max(0, math.floor((sec or 0) * 10 + 0.5))
    local tenths = t % 10
    local whole = math.floor(t / 10)
    return string.format('%02d:%02d.%d', math.floor(whole / 60), whole % 60, tenths)
end

local function isLawCar(idx)
    local name = ac.getDriverName(idx)
    if not name or #name == 0 then return false end
    return name:sub(1, 11) == 'Police Unit' or name:sub(1, 7) == 'Phantom'
end

local function ensureSiren()
    if sirenPlayer or not ui or not ui.MediaPlayer then return end
    local ok, mp = pcall(function()
        local p = ui.MediaPlayer()
        p:setSource(SIREN_URL)
        p:setLooping(true)
        p:setAutoPlay(false)
        p:setVolume(0)
        return p
    end)
    if ok and mp then
        sirenPlayer = mp
    end
end

local function parsePursuitJson(body, myName)
    if not body or #body == 0 then return end
    -- Parse leaderboard entries: {"name":"...","bestSec":12.3}
    local lb = {}
    local lbBlock = body:match('"leaderboard"%s*:%s*(%b[])')
    if lbBlock then
        for name, sec in lbBlock:gmatch('"name"%s*:%s*"([^"]*)"%s*,%s*"bestSec"%s*:%s*([%d%.]+)') do
            table.insert(lb, { name = name, bestSec = tonumber(sec) or 0 })
        end
    end
    leaderboard = lb

    -- Parse active pursuit timer for this player
    local actBlock = body:match('"active"%s*:%s*(%b{})')
    local found = false
    if actBlock and myName and #myName > 0 then
        local esc = myName:gsub('([%^%$%(%)%%%.%[%]%*%+%-%?])', '%%%1')
        local pSec, pCh = actBlock:match('"' .. esc .. '"%s*:%s*{%s*"sec"%s*:%s*([%d%.]+)%s*,%s*"chasers"%s*:%s*(%d+)')
        if pSec then
            serverActiveSec = tonumber(pSec) or 0
            serverChasers = tonumber(pCh) or 1
            isServerPursuit = true
            found = true
        end
    end
    if not found then
        isServerPursuit = false
        serverActiveSec = 0
        serverChasers = 0
    end

    -- Parse latest touch/tag event for flash alert
    local ltBlock = body:match('"lastTouch"%s*:%s*(%b{})')
    if ltBlock then
        local ts = tonumber(ltBlock:match('"ts"%s*:%s*(%d+)') or '0') or 0
        local plr = ltBlock:match('"player"%s*:%s*"([^"]*)"') or ''
        local sec = tonumber(ltBlock:match('"sec"%s*:%s*([%d%.]+)') or '0') or 0
        local by = ltBlock:match('"by"%s*:%s*"([^"]*)"') or ''
        if lastSeenTouchTs == 0 then
            lastSeenTouchTs = ts
        elseif ts > lastSeenTouchTs then
            lastSeenTouchTs = ts
            if myName == '' or plr == myName then
                caughtFlashTimer = 2.6
                caughtLastSec = sec
                caughtBy = by
            end
        end
    end
end

function script.update(dt)
    simTime = simTime + dt
    if caughtFlashTimer > 0 then caughtFlashTimer = math.max(0, caughtFlashTimer - dt) end
    local sim = ac.getSim()
    local player = ac.getCar(0)
    if not sim or not player then
        activeUnitDist = 9999
        activeChasers = 0
        return
    end

    local bestDist = 170
    local relSpd = 0
    local chasers = 0
    for i = 1, (sim.carsCount or 0) - 1 do
        if isLawCar(i) then
            local car = ac.getCar(i)
            if car and car.isActive and car.hazardLights then
                chasers = chasers + 1
                local dist = car.position:distance(player.position)
                if dist < bestDist then
                    bestDist = dist
                    relSpd = ((car.speedKmh or 0) - (player.speedKmh or 0)) / 3.6
                end
            end
        end
    end
    activeUnitDist = bestDist
    activeRelSpeed = relSpd
    activeChasers = chasers

    -- Poll live pursuit timer & server leaderboard non-blockingly at ~3 Hz
    pollTimer = pollTimer - dt
    if pollTimer <= 0 and web and web.get then
        pollTimer = 0.35
        local myName = ac.getDriverName(0) or ''
        pcall(function()
            web.get(STATE_URL, function(err, resp)
                if not err and resp and resp.body then
                    pcall(parsePursuitJson, resp.body, myName)
                end
            end)
        end)
    end

    if isServerPursuit then
        serverActiveSec = serverActiveSec + dt
    end

    -- Proximity-scaled looping siren audio
    if activeUnitDist < 165 then
        ensureSiren()
        if sirenPlayer then
            local t = math.max(0, math.min(1, 1.0 - activeUnitDist / 165.0))
            local vol = (t ^ 1.85) * 0.13
            pcall(function()
                sirenPlayer:setVolume(vol)
                if sirenPlayer.setPitch then
                    local pitch = math.max(0.92, math.min(1.10, 1.0 + activeRelSpeed * 0.0025))
                    sirenPlayer:setPitch(pitch)
                end
                if not sirenStarted then
                    sirenPlayer:play()
                    sirenStarted = true
                end
            end)
        end
    elseif sirenPlayer and sirenStarted then
        pcall(function()
            sirenPlayer:setVolume(0)
            sirenPlayer:pause()
        end)
        sirenStarted = false
    end
end

function script.draw3D()
    local sim = ac.getSim()
    if not sim or not render then return end
    local cycle = simTime % 0.88
    local redOn = (cycle < 0.09) or (cycle >= 0.16 and cycle < 0.25)
    local blueOn = (cycle >= 0.44 and cycle < 0.53) or (cycle >= 0.60 and cycle < 0.69)

    local redBright = rgbm(6.5, 0.12, 0.14, 0.85)
    local redDim = rgbm(1.0, 0.04, 0.05, 0.35)
    local blueBright = rgbm(0.12, 0.42, 6.5, 0.85)
    local blueDim = rgbm(0.04, 0.12, 1.0, 0.35)

    for i = 1, (sim.carsCount or 0) - 1 do
        if isLawCar(i) then
            local car = ac.getCar(i)
            if car and car.isActive and car.hazardLights and car.position and car.up and car.side then
                local roof = car.position + car.up * 1.48
                local rOuter = roof - car.side * 0.46
                local rInner = roof - car.side * 0.18
                local bInner = roof + car.side * 0.18
                local bOuter = roof + car.side * 0.46
                local rCol = redOn and redBright or redDim
                local bCol = blueOn and blueBright or blueDim
                local rSize = redOn and 0.24 or 0.10
                local bSize = blueOn and 0.24 or 0.10

                pcall(function()
                    if render.setBlendMode and render.BlendMode then
                        render.setBlendMode(render.BlendMode.AlphaBlend)
                    end
                    if render.debugPoint then
                        render.debugPoint(rOuter, rSize, rCol)
                        render.debugPoint(rInner, rSize * 0.82, rCol)
                        render.debugPoint(bInner, bSize * 0.82, bCol)
                        render.debugPoint(bOuter, bSize, bCol)
                        if car.look then
                            local grille = car.position + car.up * 0.62 + car.look * 1.95
                            if redOn then
                                render.debugPoint(grille - car.side * 0.32, 0.16, redBright)
                            elseif blueOn then
                                render.debugPoint(grille + car.side * 0.32, 0.16, blueBright)
                            end
                        end
                    end
                end)
            end
        end
    end
end

function script.drawUI()
    local sim = ac.getSim()
    if not sim then return end
    local w = sim.windowWidth or 1920
    local h = sim.windowHeight or 1080

    -- 1. Subtle screen-edge red/blue double-flash strobe reflections when chasing
    if activeUnitDist < 165 then
        local t = math.max(0, math.min(1, 1.0 - activeUnitDist / 165.0))
        local strength = (t * t) * 0.13
        local cycle = simTime % 0.88
        local redPulse = 0.0
        if cycle < 0.09 then
            redPulse = 1.0 - (cycle / 0.09) * 0.2
        elseif cycle >= 0.16 and cycle < 0.25 then
            redPulse = 0.95 - ((cycle - 0.16) / 0.09) * 0.25
        elseif cycle < 0.34 then
            redPulse = 0.18
        end
        local bluePulse = 0.0
        if cycle >= 0.44 and cycle < 0.53 then
            bluePulse = 1.0 - ((cycle - 0.44) / 0.09) * 0.2
        elseif cycle >= 0.60 and cycle < 0.69 then
            bluePulse = 0.95 - ((cycle - 0.60) / 0.09) * 0.25
        elseif cycle >= 0.69 and cycle < 0.78 then
            bluePulse = 0.18
        end

        local rA = strength * redPulse
        local bA = strength * bluePulse
        local edgeW = w * 0.18
        local topH = h * 0.12
        local botH = h * 0.08

        if ui.drawRectFilledMultiColor then
            if rA > 0.004 then
                local rSolid = rgbm(1.0, 0.08, 0.14, rA)
                local rTop = rgbm(1.0, 0.08, 0.14, rA * 0.68)
                local rBot = rgbm(1.0, 0.08, 0.14, rA * 0.35)
                local rZero = rgbm(1.0, 0.08, 0.14, 0.0)
                ui.drawRectFilledMultiColor(vec2(0, 0), vec2(edgeW, h), rSolid, rZero, rZero, rSolid)
                ui.drawRectFilledMultiColor(vec2(0, 0), vec2(w * 0.62, topH), rTop, rZero, rZero, rZero)
                ui.drawRectFilledMultiColor(vec2(0, h - botH), vec2(w * 0.48, h), rZero, rZero, rZero, rBot)
            end
            if bA > 0.004 then
                local bSolid = rgbm(0.08, 0.45, 1.0, bA)
                local bTop = rgbm(0.08, 0.45, 1.0, bA * 0.68)
                local bBot = rgbm(0.08, 0.45, 1.0, bA * 0.35)
                local bZero = rgbm(0.08, 0.45, 1.0, 0.0)
                ui.drawRectFilledMultiColor(vec2(w - edgeW, 0), vec2(w, h), bZero, bSolid, bSolid, bZero)
                ui.drawRectFilledMultiColor(vec2(w * 0.38, 0), vec2(w, topH), bZero, bTop, bZero, bZero)
                ui.drawRectFilledMultiColor(vec2(w * 0.52, h - botH), vec2(w, h), bZero, bZero, bBot, bZero)
            end
        end
    end

    -- 2. Compact top-right live Pursuit Timer & Top Escapes Server Leaderboard (only when relevant)
    local showPanel = isServerPursuit or activeChasers > 0 or caughtFlashTimer > 0 or #leaderboard > 0
    if not showPanel then return end

    local px = w - 234
    local py = 22
    local pw = 212
    ui.pushDWriteFont('Segoe UI')

    if caughtFlashTimer > 0 then
        local a = math.min(1, caughtFlashTimer)
        ui.drawRectFilled(vec2(px, py), vec2(px + pw, py + 44), rgbm(0.18, 0.04, 0.05, 0.85 * a), 8)
        ui.drawRect(vec2(px, py), vec2(px + pw, py + 44), rgbm(0.95, 0.25, 0.28, 0.9 * a), 8, ui.CornerFlags.All, 1.2)
        ui.setCursor(vec2(px + 12, py + 7))
        ui.dwriteText('CONTACT! TIMER RESET', 11, rgbm(1.0, 0.42, 0.42, a))
        ui.setCursor(vec2(px + 12, py + 23))
        ui.dwriteText(string.format('%s  (%s)', fmtTime(caughtLastSec), caughtBy), 11, rgbm(0.92, 0.92, 0.95, 0.9 * a))
        py = py + 52
    elseif isServerPursuit then
        local ch = serverChasers > 0 and serverChasers or activeChasers
        local accent = (math.floor(simTime * 5) % 2 == 0) and rgbm(0.95, 0.25, 0.28, 0.75) or rgbm(0.22, 0.52, 1.0, 0.75)
        ui.drawRectFilled(vec2(px, py), vec2(px + pw, py + 48), rgbm(0.05, 0.05, 0.07, 0.76), 8)
        ui.drawRect(vec2(px, py), vec2(px + pw, py + 48), accent, 8, ui.CornerFlags.All, 1.0)
        ui.setCursor(vec2(px + 12, py + 6))
        ui.dwriteText(string.format('PURSUIT  •  %d units', ch), 10.5, rgbm(0.75, 0.78, 0.85, 0.95))
        ui.setCursor(vec2(px + 12, py + 21))
        ui.dwriteText(fmtTime(serverActiveSec), 19, rgbm(1, 1, 1, 0.96))
        py = py + 56
    end

    if #leaderboard > 0 then
        local rows = math.min(5, #leaderboard)
        local lh = 26 + rows * 17
        ui.drawRectFilled(vec2(px, py), vec2(px + pw, py + lh), rgbm(0.05, 0.05, 0.07, 0.68), 8)
        ui.drawRect(vec2(px, py), vec2(px + pw, py + lh), rgbm(0.20, 0.22, 0.27, 0.75), 8, ui.CornerFlags.All, 1.0)
        ui.setCursor(vec2(px + 12, py + 6))
        ui.dwriteText('TOP ESCAPES', 10, rgbm(0.60, 0.64, 0.72, 0.95))
        for r = 1, rows do
            local entry = leaderboard[r]
            local ry = py + 22 + (r - 1) * 17
            ui.setCursor(vec2(px + 12, ry))
            local shortName = entry.name
            if #shortName > 14 then shortName = shortName:sub(1, 13) .. '.' end
            ui.dwriteText(string.format('%d. %s', r, shortName), 11, rgbm(0.90, 0.92, 0.96, 0.92))
            ui.setCursor(vec2(px + pw - 62, ry))
            ui.dwriteText(fmtTime(entry.bestSec), 11, r == 1 and rgbm(0.98, 0.80, 0.25, 0.95) or rgbm(0.45, 0.72, 1.0, 0.92))
        end
    end

    ui.popDWriteFont()
end
"#;

pub struct ScriptHttpServer {
    stop_flag: Option<Arc<AtomicBool>>,
    active_port: Option<u16>,
}

impl Default for ScriptHttpServer {
    fn default() -> Self {
        Self::new()
    }
}

impl ScriptHttpServer {
    pub fn new() -> Self {
        Self {
            stop_flag: None,
            active_port: None,
        }
    }

    pub fn start(&mut self, port: u16, server_dir: std::path::PathBuf) -> Result<u16, String> {
        if self.active_port == Some(port) && self.stop_flag.is_some() {
            return Ok(port);
        }
        self.stop();

        let listener = TcpListener::bind(("0.0.0.0", port))
            .map_err(|e| format!("Failed to bind port {} for CSP script server: {}", port, e))?;
        let _ = listener.set_nonblocking(true);

        let stop = Arc::new(AtomicBool::new(false));
        let stop_clone = Arc::clone(&stop);

        thread::spawn(move || {
            let overtake_body = NO_HESI_OVERTAKE_LUA.as_bytes();
            let siren_wav = generate_police_siren_wav();
            let state_path = server_dir
                .join("plugins")
                .join("StreetRacersPlugin")
                .join("pursuit_state.json");
            let empty_state = br#"{"active":{},"leaderboard":[],"lastTouch":null}"#;

            while !stop_clone.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_read_timeout(Some(std::time::Duration::from_millis(400)));
                        let mut req_buf = [0u8; 1024];
                        let n = stream.read(&mut req_buf).unwrap_or(0);
                        let req_text = String::from_utf8_lossy(&req_buf[..n]);
                        let first_line = req_text.lines().next().unwrap_or("");
                        let host = req_text
                            .lines()
                            .find_map(|l| {
                                let lower = l.to_ascii_lowercase();
                                if lower.starts_with("host:") {
                                    Some(l[5..].trim().to_string())
                                } else {
                                    None
                                }
                            })
                            .unwrap_or_else(|| format!("127.0.0.1:{}", port));

                        if first_line.contains("/siren.wav") {
                            let header = format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: audio/wav\r\nContent-Length: {}\r\nCache-Control: public, max-age=3600\r\nConnection: close\r\n\r\n",
                                siren_wav.len()
                            );
                            let _ = stream.write_all(header.as_bytes());
                            let _ = stream.write_all(&siren_wav);
                            let _ = stream.flush();
                        } else if first_line.contains("/pursuit_state.json") {
                            let body_vec = std::fs::read(&state_path).unwrap_or_else(|_| empty_state.to_vec());
                            let header = format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: application/json; charset=utf-8\r\nCache-Control: no-store\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                body_vec.len()
                            );
                            let _ = stream.write_all(header.as_bytes());
                            let _ = stream.write_all(&body_vec);
                            let _ = stream.flush();
                        } else if first_line.contains("/police_lights.lua") {
                            let siren_url = format!("http://{}/siren.wav", host);
                            let state_url = format!("http://{}/pursuit_state.json", host);
                            let rendered = POLICE_LIGHTS_LUA
                                .replace("__SIREN_URL__", &siren_url)
                                .replace("__STATE_URL__", &state_url);
                            let body = rendered.as_bytes();
                            let header = format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                body.len()
                            );
                            let _ = stream.write_all(header.as_bytes());
                            let _ = stream.write_all(body);
                            let _ = stream.flush();
                        } else {
                            let header = format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                overtake_body.len()
                            );
                            let _ = stream.write_all(header.as_bytes());
                            let _ = stream.write_all(overtake_body);
                            let _ = stream.flush();
                        }
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(std::time::Duration::from_millis(60));
                    }
                    Err(_) => {
                        thread::sleep(std::time::Duration::from_millis(120));
                    }
                }
            }
        });

        self.stop_flag = Some(stop);
        self.active_port = Some(port);
        Ok(port)
    }

    pub fn stop(&mut self) {
        if let Some(flag) = self.stop_flag.take() {
            flag.store(true, Ordering::Relaxed);
        }
        self.active_port = None;
    }
}

impl Drop for ScriptHttpServer {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_valid_looping_police_siren_wav() {
        let wav = generate_police_siren_wav();
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(&wav[12..16], b"fmt ");
        assert_eq!(&wav[36..40], b"data");
        // 4.4s * 22050 Hz * 2 bytes/sample + 44 header = 194084 bytes
        assert_eq!(wav.len(), 44 + ((22_050.0_f32 * 4.4) as usize) * 2);
        // Ensure non-silent audio waveform
        assert!(wav[200..400].iter().any(|&b| b != 0));
    }
}
