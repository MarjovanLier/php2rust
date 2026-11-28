<?php

declare(strict_types=1);

namespace App\Http\Controllers;

use App\Http\Requests\StoreTaskRequest;
use App\Models\Project;
use App\Models\Task;
use Illuminate\Http\JsonResponse;
use Illuminate\Http\Request;

final class TaskController
{
    public function store(StoreTaskRequest $request, Project $project): JsonResponse
    {
        // The rule `min:1` leaves 0 for a missing or null value only, which stays null.
        $hours = null;
        if ($request->integer('hours') !== 0) {
            $hours = $request->integer('hours');
        }
        $task = $project->tasks()->create([
            'title' => $request->string('title')->toString(),
            'hours' => $hours,
            'done' => false,
        ]);
        return new JsonResponse(['id' => $task->id, 'title' => $task->title, 'done' => $task->done], 201);
    }

    public function update(Request $request, Task $task): JsonResponse
    {
        // Typed reads (ADR 0015); a key the request leaves out keeps the task's value.
        if ($request->has('title')) {
            $task->title = $request->string('title')->toString();
        }
        if ($request->has('done')) {
            $task->done = $request->boolean('done');
        }
        $task->save();
        return new JsonResponse(['id' => $task->id, 'title' => $task->title, 'done' => $task->done]);
    }
}
