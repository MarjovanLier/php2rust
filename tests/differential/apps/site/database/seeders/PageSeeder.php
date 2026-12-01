<?php

declare(strict_types=1);

namespace Database\Seeders;

use Illuminate\Database\Seeder;
use Illuminate\Support\Facades\DB;

/**
 * The page rows of the site's e2e fixture, with fixed times so both sides read the same.
 */
final class PageSeeder extends Seeder
{
    public function run(): void
    {
        DB::table('pages')->insert([
            'slug' => 'opening-hours',
            'title' => 'Opening hours & days',
            'content' => 'Open on <weekdays>.',
            'created_at' => '2025-02-01 09:00:00',
            'updated_at' => '2025-02-01 09:00:00',
        ]);
    }
}
