--[[
* fpscap - custom frame rate limiter for Play Squad Arcade XI.
*
* Written to the client by the Play Squad Arcade XI launcher when a custom
* frame rate is chosen. FFXI's own limiter (the /fps divisor) only allows
* 60 / n FPS, so the launcher sets the divisor to 0 (uncapped) and this addon
* paces frames to the chosen rate.
*
* Commands:
*   /fpscap            Show the current limit.
*   /fpscap <15-240>   Set the limit (also sets /fps 0).
*   /fpscap off        Stop limiting (the game stays uncapped).
--]]

addon.name    = 'fpscap';
addon.author  = 'Play Squad Arcade XI';
addon.version = '1.0';
addon.desc    = 'Limits the uncapped frame rate to a custom value.';

require('common');
local chat = require('chat');
local ffi  = require('ffi');

ffi.cdef[[
int      QueryPerformanceCounter(int64_t* count);
int      QueryPerformanceFrequency(int64_t* freq);
void     Sleep(uint32_t ms);
uint32_t timeBeginPeriod(uint32_t period);
uint32_t timeEndPeriod(uint32_t period);
]]

local C     = ffi.C;
local winmm = ffi.load('winmm');

-- Replaced by the launcher when it writes this file.
local DEFAULT_FPS = {{TARGET_FPS}};
local MIN_FPS, MAX_FPS = 15, 240;

local counter = ffi.new('int64_t[1]');
local function now()
    C.QueryPerformanceCounter(counter);
    return tonumber(counter[0]);
end

C.QueryPerformanceFrequency(counter);
local freq    = tonumber(counter[0]);
local sleepMs = freq / 1000 * 2; -- sleep while more than ~2 ms remain, spin after

local cap = {
    fps      = 0,
    interval = 0,   -- ticks per frame
    deadline = 0,   -- tick time the next frame may present at
};

local function set_limit(fps)
    if (fps == nil or fps <= 0) then
        cap.fps, cap.interval = 0, 0;
        return;
    end
    cap.fps      = fps;
    cap.interval = freq / fps;
    cap.deadline = 0;
end

ashita.events.register('load', 'load_cb', function ()
    winmm.timeBeginPeriod(1);
    set_limit(DEFAULT_FPS);
end);

ashita.events.register('unload', 'unload_cb', function ()
    winmm.timeEndPeriod(1);
end);

ashita.events.register('d3d_present', 'present_cb', function ()
    if (cap.interval == 0) then
        return;
    end

    local t = now();
    if (cap.deadline == 0 or t - cap.deadline > cap.interval) then
        -- First frame, or we fell more than a frame behind: resync.
        cap.deadline = t + cap.interval;
        return;
    end

    while (true) do
        local remaining = cap.deadline - now();
        if (remaining <= 0) then
            break;
        end
        if (remaining > sleepMs) then
            C.Sleep(1);
        end
    end
    cap.deadline = cap.deadline + cap.interval;
end);

ashita.events.register('command', 'command_cb', function (e)
    local args = e.command:args();
    if (#args == 0 or not args[1]:any('/fpscap')) then
        return;
    end
    e.blocked = true;

    if (#args == 1) then
        local state = cap.fps > 0 and (tostring(cap.fps) .. ' FPS') or 'off';
        print(chat.header(addon.name):append(chat.message('Frame rate limit: ')):append(chat.success(state)));
        return;
    end

    if (args[2]:any('off')) then
        set_limit(0);
        print(chat.header(addon.name):append(chat.message('Frame rate limit off (game is uncapped).')));
        return;
    end

    local fps = tonumber(args[2]);
    if (fps == nil or fps < MIN_FPS or fps > MAX_FPS) then
        print(chat.header(addon.name):append(chat.error(('Usage: /fpscap <%d-%d> | off'):format(MIN_FPS, MAX_FPS))));
        return;
    end

    fps = math.floor(fps);
    AshitaCore:GetChatManager():QueueCommand(1, '/fps 0');
    set_limit(fps);
    print(chat.header(addon.name):append(chat.message('Frame rate limit set to: ')):append(chat.success(tostring(fps) .. ' FPS')));
end);
