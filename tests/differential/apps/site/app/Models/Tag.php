<?php

declare(strict_types=1);

namespace App\Models;

use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\SoftDeletes;

/**
 * A tag that an editor gives pages.
 */
final class Tag extends Model
{
    use SoftDeletes;

    protected $fillable = [
        'name',
        'slug',
    ];
}
