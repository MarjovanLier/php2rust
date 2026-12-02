<?php

declare(strict_types=1);

namespace App;

use Illuminate\Database\Eloquent\Model;
use Illuminate\Support\Carbon;

// A date method outside the converted list, a save that Laravel stamps, and a create that
// Laravel stores in its own date format all stop.
/**
 * @property Carbon $created_at
 * @property Carbon $updated_at
 */
final class Post extends Model
{
    protected $fillable = ['title', 'created_at'];
}

function tomorrow(Post $post): string
{
    return $post->created_at->addDay()->format('Y-m-d');
}

function keep(Post $post): bool
{
    return $post->save();
}

function write(): Post
{
    return Post::create(['title' => 'a', 'created_at' => '2020-01-01 00:00:00']);
}
