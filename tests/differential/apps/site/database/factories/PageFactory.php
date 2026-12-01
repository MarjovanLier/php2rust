<?php

declare(strict_types=1);

namespace Database\Factories;

use App\Models\Page;
use Illuminate\Database\Eloquent\Factories\Factory;

/**
 * Pages for tests of the demo site; the site itself never calls it.
 *
 * @extends Factory<Page>
 */
final class PageFactory extends Factory
{
    protected $model = Page::class;

    /**
     * @return array<string, string>
     */
    public function definition(): array
    {
        return [
            'slug' => 'opening-hours',
            'title' => 'Opening hours',
            'content' => 'Open on weekdays.',
        ];
    }
}
