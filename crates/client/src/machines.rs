//! The machines that are connected to, each once.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::{Arc, Mutex};

use base::{Error, lock};
use logic::Host;

use crate::connection::{Connection, State, Times};
use crate::ssh::Ssh;

/// Told whenever something changes between here and a machine.
type Tell = Arc<dyn Fn(&Host, &State) + Send + Sync>;

/// One connection to each machine, for everything that wants something of it. It is made when first
/// asked for, and ends by itself when nothing has used it for a while. Dropped, all of them end.
pub struct Machines {
    ssh: Arc<Ssh>,
    times: Times,
    tell: Tell,
    open: Mutex<BTreeMap<String, Arc<Connection>>>,
}

impl fmt::Debug for Machines {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Machines").field("ssh", &self.ssh).finish_non_exhaustive()
    }
}

impl Machines {
    #[must_use]
    pub fn new(
        ssh: Ssh,
        times: Times,
        tell: impl Fn(&Host, &State) + Send + Sync + 'static,
    ) -> Self {
        let (ssh, tell) = (Arc::new(ssh), Arc::new(tell));
        Self { ssh, times, tell, open: Mutex::default() }
    }

    #[must_use]
    pub fn ssh(&self) -> &Ssh {
        &self.ssh
    }

    /// The connection to `host`: the one that there is, unless it has ended.
    ///
    /// # Errors
    /// When the system has no room for one more.
    pub fn connect(&self, host: &Host) -> Result<Arc<Connection>, Error> {
        let mut open = lock(&self.open);
        if let Some(connection) = open.get(host.as_str()).filter(|open| open.is_ready_to_use()) {
            return Ok(Arc::clone(connection));
        }
        let (told, tell) = (host.clone(), Arc::clone(&self.tell));
        let connection =
            Connection::start(host, &self.ssh, self.times, move |state| tell(&told, state))?;
        let connection = Arc::new(connection);
        open.insert(host.as_str().to_owned(), Arc::clone(&connection));
        Ok(connection)
    }

    /// Ends every connection, as before the machine sleeps. Whoever still looks at a folder there
    /// connects again.
    pub fn close_all(&self) {
        for connection in std::mem::take(&mut *lock(&self.open)).values() {
            connection.close();
        }
    }

    /// Those that were connected to, or tried, by name.
    #[must_use]
    pub fn hosts(&self) -> Vec<String> {
        lock(&self.open).keys().cloned().collect()
    }
}
