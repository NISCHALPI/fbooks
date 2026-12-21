//! Who may do what to whom (BUGS.md, roles).

use uuid::Uuid;

use crate::session::Role;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Suspend,
    Unsuspend,
    MakeAdmin,
    MakeMember,
    SetUploadLimit,
    /// See the titles of their personal books, and remove one (Q5).
    ModerateBooks,
    /// Soft delete, with a reason, and undo it (#15).
    Remove,
    /// Hard delete.
    DeleteNow,
}

/// Nobody acts on an owner or on themselves. Only owners act on admins or choose who is one.
/// The one thing an owner does to themselves is set their own upload limit.
pub fn allowed(actor: (Uuid, Role), target: (Uuid, Role), action: Action) -> bool {
    let ((actor_id, actor), (target_id, target)) = (actor, target);
    if actor_id == target_id {
        return actor == Role::Owner && action == Action::SetUploadLimit;
    }
    if target == Role::Owner {
        return false;
    }
    match actor {
        Role::Owner => true,
        Role::Admin => {
            target == Role::Member
                && matches!(
                    action,
                    Action::Suspend
                        | Action::Unsuspend
                        | Action::SetUploadLimit
                        | Action::ModerateBooks
                        | Action::Remove
                )
        }
        Role::Member => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Role::{Admin, Member, Owner};

    #[test]
    fn the_roles_table() {
        let (actor_id, target_id) = (Uuid::from_u128(1), Uuid::from_u128(2));
        // (actor, target, may suspend, unsuspend, set a limit, moderate books or soft delete,
        // may appoint or remove as admin, or hard delete)
        let table = [
            (Member, Member, false, false),
            (Member, Admin, false, false),
            (Member, Owner, false, false),
            (Admin, Member, true, false),
            (Admin, Admin, false, false),
            (Admin, Owner, false, false),
            (Owner, Member, true, true),
            (Owner, Admin, true, true),
            (Owner, Owner, false, false),
        ];
        for (actor, target, suspend, appoint) in table {
            for (action, expected) in [
                (Action::Suspend, suspend),
                (Action::Unsuspend, suspend),
                (Action::SetUploadLimit, suspend),
                (Action::ModerateBooks, suspend),
                (Action::Remove, suspend),
                (Action::DeleteNow, appoint),
                (Action::MakeAdmin, appoint),
                (Action::MakeMember, appoint),
            ] {
                let got = allowed((actor_id, actor), (target_id, target), action);
                assert_eq!(got, expected, "{actor:?} {action:?} {target:?}");
                let own_limit = actor == Owner && action == Action::SetUploadLimit;
                assert_eq!(
                    allowed((actor_id, actor), (actor_id, target), action),
                    own_limit,
                    "on themselves"
                );
            }
        }
    }
}
