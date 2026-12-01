<?php

declare(strict_types=1);

use Illuminate\Database\Migrations\Migration;
use Illuminate\Database\Schema\Blueprint;
use Illuminate\Support\Facades\Schema;

// Notices that an editor writes in an admin the site does not serve.
return new class extends Migration {
    public function up(): void
    {
        Schema::create('notices', static function (Blueprint $table): void {
            $table->id();
            $table->string('text');
            $table->timestamps();
        });
    }

    public function down(): void
    {
        Schema::dropIfExists('notices');
    }
};
