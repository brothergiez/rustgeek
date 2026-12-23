//! Users and posts, kept in memory to keep the example self-contained. The
//! `tasks-api` example shows the same layer backed by PostgreSQL.

use std::sync::{Mutex, MutexGuard, PoisonError};

use rustgeek::auth::Claims;
use rustgeek::prelude::*;

#[derive(Debug, Clone, Serialize)]
pub struct User {
    pub id: u64,
    pub email: String,
    pub role: String,
    #[serde(skip)]
    pub password_hash: String,
}

impl User {
    /// What access tokens say about the user. Permissions are not included:
    /// they come from the server's role definitions.
    pub fn claims(&self) -> Claims {
        Claims::new(self.id.to_string()).role(&self.role)
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Post {
    pub id: u64,
    pub author_id: String,
    pub title: String,
}

#[derive(Default)]
pub struct Store {
    data: Mutex<Data>,
}

#[derive(Default)]
struct Data {
    users: Vec<User>,
    posts: Vec<Post>,
    next_post_id: u64,
}

impl Store {
    fn data(&self) -> MutexGuard<'_, Data> {
        self.data.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Returns `None` when the email is already registered.
    pub fn create_user(&self, email: &str, password_hash: String, role: &str) -> Option<User> {
        let mut data = self.data();
        if data.users.iter().any(|user| user.email == email) {
            return None;
        }
        let user = User {
            id: data.users.len() as u64 + 1,
            email: email.to_owned(),
            role: role.to_owned(),
            password_hash,
        };
        data.users.push(user.clone());
        Some(user)
    }

    pub fn user_by_email(&self, email: &str) -> Option<User> {
        self.data()
            .users
            .iter()
            .find(|user| user.email == email)
            .cloned()
    }

    pub fn user(&self, id: &str) -> Option<User> {
        self.data()
            .users
            .iter()
            .find(|user| user.id.to_string() == id)
            .cloned()
    }

    pub fn users(&self) -> Vec<User> {
        self.data().users.clone()
    }

    pub fn set_role(&self, id: &str, role: &str) -> Option<User> {
        let mut data = self.data();
        let user = data
            .users
            .iter_mut()
            .find(|user| user.id.to_string() == id)?;
        user.role = role.to_owned();
        Some(user.clone())
    }

    pub fn create_post(&self, author_id: &str, title: &str) -> Post {
        let mut data = self.data();
        data.next_post_id += 1;
        let post = Post {
            id: data.next_post_id,
            author_id: author_id.to_owned(),
            title: title.to_owned(),
        };
        data.posts.push(post.clone());
        post
    }

    pub fn posts(&self) -> Vec<Post> {
        self.data().posts.clone()
    }

    pub fn post(&self, id: u64) -> Option<Post> {
        self.data().posts.iter().find(|post| post.id == id).cloned()
    }

    pub fn delete_post(&self, id: u64) {
        self.data().posts.retain(|post| post.id != id);
    }
}
