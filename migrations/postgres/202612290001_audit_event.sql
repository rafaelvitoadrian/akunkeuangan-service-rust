-- One row per request that changed data or tried to log in. Its entries are in
-- auditevententry. IF NOT EXISTS keeps a table imported from the legacy service.
CREATE TABLE IF NOT EXISTS auditevent (
    eventid TEXT PRIMARY KEY,
    eventname TEXT,
    eventtype TEXT,
    parentid TEXT,
    username TEXT,
    participantmainid TEXT,
    eventtimestamp TIMESTAMP,
    nanosecondsontimestamp INTEGER,
    remotehost TEXT
);
CREATE INDEX IF NOT EXISTS auditevent_time_idx ON auditevent(eventtimestamp DESC);
