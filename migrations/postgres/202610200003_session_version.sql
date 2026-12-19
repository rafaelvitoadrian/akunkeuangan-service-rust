-- Each account gets an independent, opaque session generation. Rotate in the
-- same transaction as credential, identity, suspension or deletion changes.
ALTER TABLE users ADD COLUMN session_version uuid NOT NULL DEFAULT gen_random_uuid();

CREATE FUNCTION rotate_user_session() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF NEW.ident_master IS NULL AND
       ROW(NEW.email,NEW.pwd,NEW.password,NEW.salt,NEW.ident_activationtype,NEW.ident_revisionstate)
       IS DISTINCT FROM
       ROW(OLD.email,OLD.pwd,OLD.password,OLD.salt,OLD.ident_activationtype,OLD.ident_revisionstate) THEN
        NEW.session_version := gen_random_uuid();
    END IF;
    RETURN NEW;
END
$$;
CREATE TRIGGER rotate_user_session BEFORE UPDATE ON users
FOR EACH ROW EXECUTE FUNCTION rotate_user_session();
