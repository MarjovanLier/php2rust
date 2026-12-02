<?php

declare(strict_types=1);

namespace App\Models;

use Database\Factories\PageFactory;
use Illuminate\Database\Eloquent\Builder;
use Illuminate\Database\Eloquent\Factories\HasFactory;
use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\Relations\BelongsToMany;
use Illuminate\Database\Eloquent\SoftDeletes;
use Illuminate\Support\Carbon;

/**
 * A page of the site that an editor writes.
 *
 * @property Carbon|null $created_at
 * @property Carbon|null $updated_at
 */
final class Page extends Model
{
    /** @use HasFactory<PageFactory> */
    use HasFactory;

    use SoftDeletes;

    protected $fillable = [
        'slug',
        'title',
        'content',
    ];

    /**
     * @return BelongsToMany<Tag, $this>
     */
    public function tags(): BelongsToMany
    {
        return $this->belongsToMany(Tag::class)->withTimestamps();
    }

    /**
     * The number of words of the page's content, which only the admin would show.
     */
    public function wordCount(): int
    {
        return str_word_count((string) $this->content);
    }

    public static function findBySlug(string $slug): ?self
    {
        return self::query()->where('slug', $slug)->first();
    }

    /**
     * Pages with content, written before now.
     *
     * @param Builder<Page> $query
     * @return Builder<Page>
     */
    public function scopeWritten(Builder $query): Builder
    {
        return $query->whereNotNull('content')
            ->where('created_at', '<=', now());
    }

    /**
     * Pages with content. Through a tag's pivot table, which has its own created_at, the
     * written scope's column would be ambiguous.
     *
     * @param Builder<Page> $query
     * @return Builder<Page>
     */
    public function scopeNoted(Builder $query): Builder
    {
        return $query->whereNotNull('content');
    }
}
