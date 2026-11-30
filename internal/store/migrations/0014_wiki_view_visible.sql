-- Wiki views list the properties they show. Properties added to a database
-- used to stay out of the views made before them; no client could hide a
-- property then, so every view now shows all of its database's properties.

UPDATE wiki_view SET config = json_set(config, '$.visible', json((
    SELECT json_group_array(id) FROM (
        SELECT p.id FROM wiki_property p
        WHERE p.database_page_id = wiki_view.database_page_id
        ORDER BY p.position, p.id
    )
)));
