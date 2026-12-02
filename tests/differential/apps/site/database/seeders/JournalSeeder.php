<?php

declare(strict_types=1);

namespace Database\Seeders;

use Illuminate\Database\Seeder;
use Illuminate\Support\Facades\DB;

/**
 * The journal of the site's pagination fixture: sixteen written pages, two of them with
 * one time and three with another, so the order of equal times shows; a page without text
 * and one for a later date, which the journal leaves out; and tags with thirteen, one and
 * no noted pages, attached in another order than their ids.
 */
final class JournalSeeder extends Seeder
{
    public function run(): void
    {
        $times = [
            '2025-01-03 09:00:00',
            '2025-01-01 09:00:00',
            '2025-01-14 09:00:00',
            '2025-01-05 09:00:00',
            '2025-01-08 09:00:00',
            '2025-01-08 09:00:00',
            '2025-01-02 09:00:00',
            '2025-01-11 09:00:00',
            '2025-01-09 09:00:00',
            '2025-01-09 09:00:00',
            '2025-01-09 09:00:00',
            '2025-01-12 09:00:00',
            '2025-01-04 09:00:00',
            '2025-01-13 09:00:00',
            '2025-01-06 09:00:00',
            '2025-01-07 09:00:00',
        ];
        // Entries 5 and 6 share a title, and so do 9 to 11, for the order by title.
        $titles = [6 => 5, 10 => 9, 11 => 9];
        foreach ($times as $at => $time) {
            $number = $at + 1;
            DB::table('pages')->insert([
                'slug' => sprintf('entry-%02d', $number),
                'title' => sprintf('Entry %d', $titles[$number] ?? $number),
                'content' => sprintf('Notes of entry %d.', $number),
                'created_at' => $time,
                'updated_at' => $time,
            ]);
        }
        DB::table('pages')->insert([
            'slug' => 'draft',
            'title' => 'Draft',
            'content' => null,
            'created_at' => '2025-01-10 09:00:00',
            'updated_at' => '2025-01-10 09:00:00',
        ]);
        DB::table('pages')->insert([
            'slug' => 'later',
            'title' => 'Later',
            'content' => 'Not yet.',
            'created_at' => '2999-01-01 00:00:00',
            'updated_at' => '2999-01-01 00:00:00',
        ]);
        foreach (['Journal', 'Single', 'Empty'] as $name) {
            DB::table('tags')->insert([
                'name' => $name,
                'slug' => strtolower($name),
                'created_at' => '2025-01-01 09:00:00',
                'updated_at' => '2025-01-01 09:00:00',
            ]);
        }
        // The draft and entries 1 to 14 but the seventh, from the last id down.
        foreach ([17, 14, 13, 12, 11, 10, 9, 8, 6, 5, 4, 3, 2, 1] as $page) {
            DB::table('page_tag')->insert([
                'page_id' => $page,
                'tag_id' => 1,
                'created_at' => '2025-01-01 09:00:00',
                'updated_at' => '2025-01-01 09:00:00',
            ]);
        }
        DB::table('page_tag')->insert([
            'page_id' => 3,
            'tag_id' => 2,
            'created_at' => '2025-01-01 09:00:00',
            'updated_at' => '2025-01-01 09:00:00',
        ]);
    }
}
