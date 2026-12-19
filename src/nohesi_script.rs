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
/// Native CSP Online Lua script rendering flashing red/blue emergency lightbars
/// on active pursuing "Police Unit" and undercover "Phantom" cars, plus a compact pursuit alert pill.
pub const POLICE_LIGHTS_LUA: &str = r#"-- AC Server Launcher: Police & Undercover Phantom Red/Blue Emergency Strobes (CSP Online Lua)
local simTime = 0
local activeUnitName = nil
local activeUnitDist = 9999
local activeIsPhantom = false

local function isLawCar(idx)
    local name = ac.getDriverName(idx)
    if not name or #name == 0 then return false, false, '' end
    if name:sub(1, 11) == 'Police Unit' then return true, false, name end
    if name:sub(1, 7) == 'Phantom' then return true, true, name end
    return false, false, name
end

function script.update(dt)
    simTime = simTime + dt
    local sim = ac.getSim()
    local player = ac.getCar(0)
    if not sim or not player then
        activeUnitName = nil
        return
    end
    local bestDist = 190
    local foundName = nil
    local foundPhantom = false
    for i = 1, (sim.carsCount or 0) - 1 do
        local isLaw, isPhantom, dName = isLawCar(i)
        if isLaw then
            local car = ac.getCar(i)
            if car and car.isActive and car.hazardLights then
                local dist = car.position:distance(player.position)
                if dist < bestDist then
                    bestDist = dist
                    foundName = dName
                    foundPhantom = isPhantom
                end
            end
        end
    end
    activeUnitName = foundName
    activeUnitDist = bestDist
    activeIsPhantom = foundPhantom
end

function script.draw3D()
    local sim = ac.getSim()
    if not sim or not render then return end
    local phase = (math.floor(simTime * 11) % 2) == 0
    local redCol = rgbm(18, 0.15, 0.15, 0.95)
    local blueCol = rgbm(0.15, 0.55, 18, 0.95)
    for i = 1, (sim.carsCount or 0) - 1 do
        local isLaw, _, _ = isLawCar(i)
        if isLaw then
            local car = ac.getCar(i)
            if car and car.isActive and car.hazardLights and car.position and car.up and car.side then
                local roof = car.position + car.up * 1.48
                local leftPos = roof - car.side * 0.36
                local rightPos = roof + car.side * 0.36
                pcall(function()
                    if render.setBlendMode and render.BlendMode then
                        render.setBlendMode(render.BlendMode.AlphaBlend)
                    end
                    if render.debugPoint then
                        if phase then
                            render.debugPoint(leftPos, 0.36, redCol)
                            render.debugPoint(rightPos, 0.18, blueCol)
                        else
                            render.debugPoint(leftPos, 0.18, redCol)
                            render.debugPoint(rightPos, 0.36, blueCol)
                        end
                    end
                end)
            end
        end
    end
end

function script.drawUI()
    if not activeUnitName then return end
    local sim = ac.getSim()
    if not sim then return end
    local w = sim.windowWidth or 1920
    local cx = w * 0.5
    local flashRed = (math.floor(simTime * 8) % 2) == 0
    local accent = flashRed and rgbm(0.95, 0.18, 0.22, 0.95) or rgbm(0.18, 0.52, 1.0, 0.95)
    local x1 = cx - 150
    local x2 = cx + 150
    ui.drawRectFilled(vec2(x1, 18), vec2(x2, 54), rgbm(0.05, 0.05, 0.07, 0.86), 8)
    ui.drawRect(vec2(x1, 18), vec2(x2, 54), accent, 8, ui.CornerFlags.All, 2)
    local title = activeIsPhantom and 'PHANTOM INTERCEPT' or 'POLICE PURSUIT'
    ui.pushDWriteFont('Segoe UI')
    ui.setCursor(vec2(x1 + 14, 24))
    ui.dwriteText(string.format('%s  •  %s  (%dm)', title, activeUnitName, math.floor(activeUnitDist)), 13, accent)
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

    pub fn start(&mut self, port: u16) -> Result<u16, String> {
        if self.active_port == Some(port) && self.stop_flag.is_some() {
            return Ok(port);
        }
        self.stop();

        let listener = TcpListener::bind(("0.0.0.0", port))
            .map_err(|e| format!("Failed to bind port {} for Overtake HUD script: {}", port, e))?;
        let _ = listener.set_nonblocking(true);

        let stop = Arc::new(AtomicBool::new(false));
        let stop_clone = Arc::clone(&stop);

        thread::spawn(move || {
            let overtake_body = NO_HESI_OVERTAKE_LUA.as_bytes();
            let police_body = POLICE_LIGHTS_LUA.as_bytes();
            while !stop_clone.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_read_timeout(Some(std::time::Duration::from_millis(400)));
                        let mut req_buf = [0u8; 512];
                        let n = stream.read(&mut req_buf).unwrap_or(0);
                        let req_line = String::from_utf8_lossy(&req_buf[..n]);
                        let body = if req_line.contains("/police_lights.lua") {
                            police_body
                        } else {
                            overtake_body
                        };

                        let header = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        );
                        let _ = stream.write_all(header.as_bytes());
                        let _ = stream.write_all(body);
                        let _ = stream.flush();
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
