#include "threadmanager.h"

#include <QDebug>
#include <QThread>

ThreadManager::ThreadManager(QObject* parent)
    : QObject(parent)
{
}

ThreadManager::~ThreadManager()
{
    stopAll();
}

void ThreadManager::startWorker(const QString& name, QThread* thread, QObject* worker)
{
    if (m_workers.contains(name)) {
        stopWorker(name);
    }
    worker->moveToThread(thread);
    m_workers.insert(name, {thread, worker});
    thread->start();
    qDebug() << "ThreadManager: started worker" << name;
}

void ThreadManager::stopWorker(const QString& name)
{
    auto it = m_workers.find(name);
    if (it == m_workers.end()) {
        return;
    }
    WorkerEntry entry = it.value();
    m_workers.erase(it);

    qDebug() << "ThreadManager: stopping worker" << name;
    if (entry.thread) {
        if (entry.thread->isRunning()) {
            entry.thread->quit();
        }
        if (!entry.thread->wait(5000)) {
            qWarning() << "ThreadManager: worker" << name
                       << "did not stop within 5s, waiting for clean shutdown";
            entry.thread->wait();
        }
    }
    delete entry.worker;
    if (entry.thread) {
        entry.thread->deleteLater();
    }
}

void ThreadManager::stopAll()
{
    qDebug() << "ThreadManager: stopping all workers (" << m_workers.size() << "registered)";
    const auto names = m_workers.keys();
    for (const auto& name : names) {
        stopWorker(name);
    }
}

bool ThreadManager::isRunning(const QString& name) const
{
    auto it = m_workers.find(name);
    if (it == m_workers.end()) {
        return false;
    }
    return it->thread && it->thread->isRunning();
}
