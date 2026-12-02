<?php

declare(strict_types=1);

return [
    'example' => [
        'key' => env('EXAMPLE_KEY'),
        'name' => 'Example',
        'flag' => env('EXAMPLE_FLAG', true),
        'none' => env('EXAMPLE_NONE', false),
    ],
    // The service that tells whether a person sent a note; the tests run a stub of it.
    'check' => [
        'url' => env('CHECK_URL', 'http://127.0.0.1:9/check'),
        'secret' => env('CHECK_SECRET', 'demo-secret'),
    ],
];
