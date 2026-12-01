-- Delete one DataStore key so a test starts with a fresh player. Edit mode.
-- Needs "Enable Studio Access to API Services" in the place's Game Settings.
-- This deletes real saved data. Fill in STORE and KEY, ask the user to confirm that exact store and key, and only
-- then set CONFIRM_DELETE to true. While it is false nothing is deleted: the script only reports what it would remove.
-- Before it deletes, it saves a copy of the value in the store STORE.."_FridaeBackup" and returns the copy too.
local STORE = nil               -- DataStore name the game uses, for example "PlayerData"
local KEY = nil                 -- the exact key, for example "Player_123456"
local SCOPE = nil               -- optional scope
local CONFIRM_DELETE = false    -- true only after the user confirmed STORE and KEY
if type(STORE) ~= "string" or type(KEY) ~= "string" or STORE == "" or KEY == "" then
	return "refused: set STORE and KEY to the exact store and key first"
end
local HttpService = game:GetService("HttpService")
local DSS = game:GetService("DataStoreService")
local store = SCOPE and DSS:GetDataStore(STORE, SCOPE) or DSS:GetDataStore(STORE)
local okGet, before = pcall(function() return store:GetAsync(KEY) end)
if not okGet then return "could not read the key: " .. tostring(before) end
if before == nil then return "nothing stored under " .. KEY .. " in " .. STORE end
local okJson, snapshot = pcall(function() return HttpService:JSONEncode(before) end)
if not okJson then snapshot = "(could not encode the value as JSON)" end
if CONFIRM_DELETE ~= true then
	return "refused: CONFIRM_DELETE is false. Would remove " .. KEY .. " from " .. STORE .. ". Its value now: " .. snapshot
end
local backupStore = DSS:GetDataStore(STORE .. "_FridaeBackup")
local backupKey = KEY .. "@" .. tostring(os.time())
local okBackup, backupErr = pcall(function() backupStore:SetAsync(backupKey, before) end)
if not okBackup then return "refused: could not save a backup first, so nothing was removed: " .. tostring(backupErr) end
local ok, err = pcall(function() store:RemoveAsync(KEY) end)
if not ok then return "failed: " .. tostring(err) end
return "removed " .. KEY .. " from " .. STORE .. ". Backup kept in " .. STORE .. "_FridaeBackup under " .. backupKey .. ". Value was: " .. snapshot
