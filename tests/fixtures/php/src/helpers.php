<?php

/** Format a user for display. */
function format_user(string $name, int $id = 0): string
{
    return sprintf('%s (#%d)', $name, $id);
}

function slugify(string $text): string
{
    return strtolower($text);
}
