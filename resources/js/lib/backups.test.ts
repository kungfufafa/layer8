import { describe, expect, it } from 'vite-plus/test';

import { describeCopy, describeRemoval, selfStatusOf, statusOf } from '@/lib/backups';
import type { Backup, BackupCopy, Destination, Plan, SelfBackups } from '@/types/backups';

const second: Destination = {
    id: 2,
    name: 'Kedua',
    kind: 'sftp',
    access: 'backups_only',
    settings: {},
    folder: 'cadangan',
    checked_at: null,
    failure: null,
    failing_since: null,
    used_bytes: null,
    free_bytes: null,
    total_bytes: null,
    usage_read_at: null,
    encryption_key_id: null,
};

const copy = (changes: Partial<BackupCopy>): BackupCopy => ({
    id: 1,
    backup_destination_id: second.id,
    status: 'succeeded',
    failure: null,
    retry_at: null,
    encryption_key_id: null,
    ...changes,
});

const backup = (changes: Partial<Backup>): Backup => ({
    id: 1,
    backup_destination_id: 1,
    status: 'succeeded',
    files: [],
    failure: null,
    started_at: '2026-12-27T01:00:00Z',
    finished_at: '2026-12-27T01:05:00Z',
    is_testing: false,
    tested_at: null,
    test_failure: null,
    encryption_key_id: null,
    copy: null,
    ...changes,
});

const plan = (latest: Backup): Plan =>
    ({ is_overdue: false, backups: [latest] }) as Pick<Plan, 'is_overdue' | 'backups'> as Plan;

describe('describeCopy', () => {
    it('names the storage and why the copy failed to whoever was given that storage', () => {
        expect(describeCopy(copy({ status: 'failed', failure: 'Penuh' }), [second])).toBe(
            'Salinan ke Kedua gagal: Penuh',
        );
        expect(describeCopy(copy({ encryption_key_id: 7 }), [second])).toBe('Salinan kedua di Kedua, terenkripsi');
    });

    it('names neither to someone not given the second storage', () => {
        expect(describeCopy(copy({ status: 'failed', failure: 'Penuh' }), [])).toBe(
            'Salinan ke penyimpanan kedua gagal. Admin bisa melihat sebabnya.',
        );
        expect(describeCopy(copy({}), [])).toBe('Ada salinan kedua');
    });
});

describe('statusOf', () => {
    it('tells a backup whose copy failed apart from one that failed', () => {
        expect(statusOf(plan(backup({ copy: copy({ status: 'failed', failure: 'Penuh' }) })))).toBe('uncopied');
        expect(statusOf(plan(backup({ copy: copy({ status: 'waiting', failure: 'Penuh' }) })))).toBe('succeeded');
    });

    it('still counts a backup that does not restore as failed, whatever its copy did', () => {
        expect(
            statusOf(plan(backup({ test_failure: 'Rusak', copy: copy({ status: 'failed', failure: 'Penuh' }) }))),
        ).toBe('failed');
    });
});

describe('selfStatusOf', () => {
    it('tells a backup of Layer8 whose copy failed apart from one that failed', () => {
        const backups = (copied: BackupCopy) =>
            ({ is_overdue: false, backups: [{ status: 'succeeded', copy: copied }] }) as unknown as SelfBackups;

        expect(selfStatusOf(backups(copy({ status: 'failed', failure: 'Penuh' })))).toBe('uncopied');
        expect(selfStatusOf(backups(copy({})))).toBe('succeeded');
    });
});

describe('describeRemoval', () => {
    it('tells how many backups stay known at their copy and how many are forgotten', () => {
        expect(describeRemoval({ kept: 3, forgotten: 1 })).toBe(
            '3 backup yang salinannya sudah sampai tetap tercatat di penyimpanan salinannya. 1 backup tanpa salinan tidak tercatat lagi di Layer8.',
        );
        expect(describeRemoval({ kept: 0, forgotten: 2 })).toBe(
            '2 backup tanpa salinan tidak tercatat lagi di Layer8.',
        );
    });
});
