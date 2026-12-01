<?php

declare(strict_types=1);

namespace App;

use Illuminate\Database\Eloquent\Model;
use Illuminate\Support\Carbon;

// A date that the model's own tag types as Carbon is a field of the stored text, read as a
// date. `due_on` has no tag and `updated_at` no Carbon tag, so both are left out.
/**
 * @property Carbon|null $published_at
 * @property Carbon $created_at
 * @property string|null $updated_at
 */
final class Post extends Model
{
    protected $casts = ['published_at' => 'datetime', 'due_on' => 'datetime'];
}

function stamp(Post $post): string
{
    return $post->created_at->toIso8601String() . ' ' . $post->created_at->format('j F Y \a\t H:i');
}

function published(Post $post): string
{
    return $post->published_at?->toW3cString() ?? 'a draft';
}
