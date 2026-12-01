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
        // A date stored as a day only, which Laravel reads at the start of that day, and a
        // page that was never updated.
        DB::table('pages')->insert([
            'slug' => 'holidays',
            'title' => 'Holidays',
            'content' => null,
            'created_at' => '2025-3-4',
            'updated_at' => null,
        ]);
        // A page without a creation date, whose view reads the date with -> and throws.
        DB::table('pages')->insert([
            'slug' => 'undated',
            'title' => 'Undated',
            'content' => 'Written at some time.',
            'created_at' => null,
            'updated_at' => null,
        ]);
        // Tags of the first page, attached in another order than their ids, and one that
        // an editor deleted.
        foreach ([['Gardens', 'gardens'], ['Hours', 'hours'], ['Access', 'access'], ['Old', 'old']] as $at => [$name, $slug]) {
            DB::table('tags')->insert([
                'name' => $name,
                'slug' => $slug,
                'created_at' => '2025-02-01 09:00:00',
                'updated_at' => '2025-02-01 09:00:00',
                'deleted_at' => $slug === 'old' ? '2025-02-02 09:00:00' : null,
            ]);
        }
        foreach ([3, 1, 4, 2] as $tag) {
            DB::table('page_tag')->insert([
                'page_id' => 1,
                'tag_id' => $tag,
                'created_at' => '2025-02-01 09:00:00',
                'updated_at' => '2025-02-01 09:00:00',
            ]);
        }
        // A page written for a date that has not come yet.
        DB::table('pages')->insert([
            'slug' => 'next-season',
            'title' => 'Next season',
            'content' => 'Open all year.',
            'created_at' => '2999-01-01 00:00:00',
            'updated_at' => '2999-01-01 00:00:00',
        ]);
    }
}
