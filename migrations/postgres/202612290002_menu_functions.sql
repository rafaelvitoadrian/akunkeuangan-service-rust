-- Functions behind the menus of the web and mobile apps. Without them nobody can be
-- granted those menus. Functions that already exist, in any letter case, stay as they are.
WITH added AS (
    INSERT INTO security_function(function_name, authlevel_id, description)
    SELECT name, 2, description FROM (VALUES
        ('AkunKeuangan', 'Accounts (kantong)'),
        ('Category', 'Categories'),
        ('Transaction', 'Transactions and reports'),
        ('AI Chatbot', 'Finance assistant'),
        ('DailySchedule', 'Daily schedule'),
        ('AuditTrail', 'Audit trail'),
        ('UserRoleManagement', 'Role administration'),
        ('FileUpload', 'File upload'),
        ('Integration', 'Integration status'),
        ('SettlementInstruction', 'Settlement instructions'),
        ('API Documentation', 'API documentation'),
        ('API Logging', 'API log of the browser session'),
        ('SystemProperties', 'Application settings')
    ) AS menu(name, description)
    WHERE NOT EXISTS (SELECT 1 FROM security_function f WHERE lower(f.function_name) = lower(menu.name))
    RETURNING id
)
-- Only what was missing: administrators created at start-up could not grant it to
-- themselves. Every other role and every existing grant keeps its level.
INSERT INTO userrolefunction(role_id, function_id, accesslevel_id)
SELECT r.id, added.id, 4 FROM added CROSS JOIN userrole r
WHERE r.shortname = 'AKN_SECURITY_ADMIN' AND r.internal;
