<?php

// Laravel's global helper `now()`, as a stand-in. It is not the framework.

function now(): Illuminate\Support\Carbon
{
    return new Illuminate\Support\Carbon();
}
