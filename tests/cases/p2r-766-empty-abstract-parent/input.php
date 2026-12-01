<?php

declare(strict_types=1);

abstract class Controller {}

final class PageController extends Controller
{
    public function title(string $page): string
    {
        return 'Page ' . $page;
    }
}

echo (new PageController())->title('about'), "\n";
