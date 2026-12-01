<?php

// A small stand-in for Eloquent and its date: the parts these tests name. It is not the
// framework.

namespace Illuminate\Database\Eloquent;

abstract class Model
{
    public function __get(string $key): mixed
    {
        return null;
    }
}

namespace Illuminate\Support;

class Carbon extends \DateTime
{
    public function toIso8601String(): string
    {
        return $this->format('Y-m-d\TH:i:sP');
    }

    public function toW3cString(): string
    {
        return $this->format('Y-m-d\TH:i:sP');
    }
}
