<?php

declare(strict_types=1);

use Illuminate\Database\Migrations\Migration;
use Illuminate\Database\Schema\Blueprint;
use Illuminate\Support\Facades\Schema;

/**
 * Indexes of the columns the lists order by, which SQLite walks for an order by the column.
 */
return new class extends Migration
{
    public function up(): void
    {
        Schema::table('pages', static function (Blueprint $table): void {
            $table->index('created_at');
            $table->index('title');
        });
    }
};
