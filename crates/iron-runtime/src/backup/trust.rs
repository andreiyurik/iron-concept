use std::fs::{self, File};
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use nix::unistd::{getegid, geteuid, getgroups, setegid, seteuid, setgroups, Gid, Uid, User};

use super::places::parent_of;
use super::Failure;
use super::{plain, While};

const SUDO_USER_ID: &str = "SUDO_UID";
const SUDO_GROUP_ID: &str = "SUDO_GID";
const GROUP_MAY_WRITE: u32 = 0o020;
const OTHERS_MAY_WRITE: u32 = 0o002;
const OTHERS_OR_GROUP_MAY_ENTER: u32 = 0o011;
const ONLY_OWNERS_MAY_RENAME: u32 = 0o1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Owner {
    pub uid: u32,
    pub gid: u32,
}

impl Owner {
    pub fn of(path: &Path) -> Option<Owner> {
        fs::metadata(path).ok().map(|found| Owner { uid: found.uid(), gid: found.gid() })
    }

    pub fn named(user: &str) -> Option<Owner> {
        User::from_name(user).ok().flatten().map(|user| Owner { uid: user.uid.as_raw(), gid: user.gid.as_raw() })
    }

    pub fn behind_sudo() -> Option<Owner> {
        let id = |name: &str| std::env::var(name).ok()?.parse::<u32>().ok();
        am_root().then_some(())?;
        Some(Owner { uid: id(SUDO_USER_ID)?, gid: id(SUDO_GROUP_ID)? })
    }

    pub fn name(self) -> String {
        User::from_uid(Uid::from_raw(self.uid)).ok().flatten().map_or_else(|| format!("user {}", self.uid), |user| user.name)
    }

    pub fn take(self, file: &File) -> io::Result<()> {
        std::os::unix::fs::fchown(file, Some(self.uid), Some(self.gid))
    }
}

pub fn am_root() -> bool {
    geteuid().is_root()
}

pub fn started_by_root() -> bool {
    nix::unistd::getuid().is_root()
}

pub struct ActingAs {
    groups: Vec<Gid>,
    group: Gid,
}

impl ActingAs {
    pub fn owner(owner: Option<Owner>) -> Result<Option<ActingAs>, Failure> {
        let Some(owner) = owner.filter(|owner| am_root() && owner.uid != 0) else { return Ok(None) };
        let doing = || format!("cannot act as {}", owner.name());
        let before = ActingAs { groups: getgroups().map_err(io::Error::from).while_(doing)?, group: getegid() };
        let gid = Gid::from_raw(owner.gid);
        setgroups(&[gid])
            .and_then(|()| setegid(gid))
            .and_then(|()| seteuid(Uid::from_raw(owner.uid)))
            .map_err(io::Error::from)
            .while_(doing)?;
        Ok(Some(before))
    }

    pub fn owner_of(path: &Path) -> Result<Option<ActingAs>, Failure> {
        ActingAs::owner(Owner::of(path))
    }
}

impl Drop for ActingAs {
    fn drop(&mut self) {
        let back = seteuid(Uid::from_raw(0)).and_then(|()| setegid(self.group)).and_then(|()| setgroups(&self.groups));
        if back.is_err() {
            std::process::abort();
        }
    }
}

pub fn open_regular(path: &Path) -> io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt;
    let file = File::options().read(true).custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_NONBLOCK).open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::other("it is not a plain file"));
    }
    Ok(file)
}

pub fn as_the_folders_owner(dir: &Path, owner: Option<Owner>) -> Result<Option<ActingAs>, Failure> {
    let folder = parent_of(dir);
    let folder_owner = Owner::of(folder).filter(|owner| am_root() && owner.uid != 0);
    if let (Some(folder_owner), Some(owner)) = (folder_owner, owner) {
        if folder_owner.uid != owner.uid {
            return Err(Failure::new(format!(
                "{} is for {}, but the folder around it belongs to {}, who could change the data on its way. Give both to one user, then try again. Nothing was changed",
                plain(dir),
                owner.name(),
                folder_owner.name()
            )));
        }
    }
    let acting = ActingAs::owner(folder_owner)?;
    refuse_a_folder_others_can_change(folder)?;
    Ok(acting)
}

pub fn refuse_a_folder_others_can_change(folder: &Path) -> Result<(), Failure> {
    let me = geteuid().as_raw();
    let person = Owner::behind_sudo();
    let trusted_user = |uid: u32| uid == 0 || uid == me || person.is_some_and(|person| person.uid == uid);
    let trusted_group = |gid: u32| gid == 0 || gid == getegid().as_raw() || person.is_some_and(|person| person.gid == gid);
    let mut nobody_else_gets_this_far = false;
    let mut from_the_top: Vec<&Path> = folder.ancestors().collect();
    from_the_top.reverse();
    for step in from_the_top {
        let found = fs::symlink_metadata(step).while_(|| format!("cannot look at the folder {}", plain(step)))?;
        if !trusted_user(found.uid()) {
            let owner = Owner { uid: found.uid(), gid: found.gid() }.name();
            return Err(Failure::new(format!(
                "the folder {} belongs to {owner}, who could swap the files in it. If that is you, log in as {owner} and put sudo in front of the command \
                 instead of using a root shell; otherwise choose a folder of your own",
                plain(step)
            )));
        }
        let shared = found.mode() & OTHERS_MAY_WRITE != 0 || (found.mode() & GROUP_MAY_WRITE != 0 && !trusted_group(found.gid()));
        if shared && !nobody_else_gets_this_far && found.mode() & ONLY_OWNERS_MAY_RENAME == 0 {
            return Err(Failure::new(format!(
                "other users of this computer can change the folder {}, so one of them could swap the files or read the password hashes in them. \
                 Choose a folder of your own; if it is a USB stick, unmount it and mount it again with -o umask=077",
                plain(step)
            )));
        }
        nobody_else_gets_this_far |= found.mode() & OTHERS_OR_GROUP_MAY_ENTER == 0;
    }
    Ok(())
}
