<?php

declare(strict_types=1);

final readonly class Names
{
    public static function clean(string $name): string
    {
        $name = self::regexReplace('# {2,}#', ' ', $name);
        $name = static::regexReplace(
            ['#\bV(?=(?:an|on)\b)#', '#\bD(?=(?:e[nrs]?|u)\b)#', '#\bL(?=[ae]\b)#'],
            ['v', 'd', 'l'],
            $name,
        );
        return Names::strip('#[0-9]#', '', $name);
    }

    public function tidy(string $name): string
    {
        return self::regexReplace('#-{2,}#', '-', trim($name, ' '));
    }

    /**
     * @param list<non-empty-string>|non-empty-string $pattern
     * @param list<string>|string $replacement
     */
    private static function regexReplace(array|string $pattern, array|string $replacement, string $subject): string
    {
        return preg_replace($pattern, $replacement, $subject) ?? $subject;
    }

    private static function strip(string $pattern, string $replacement, string $subject): string
    {
        return preg_replace($pattern, $replacement, $subject) ?? '';
    }
}

foreach (['Van  Der Berg', 'De La 2Cruz', 'Le   Roux9'] as $name) {
    echo '[', Names::clean($name), "]\n";
}
echo '[', (new Names())->tidy(' a---b '), "]\n";
